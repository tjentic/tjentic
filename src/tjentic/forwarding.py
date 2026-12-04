"""Run the Rust listener so that a stop reaches it, and it answers the stop."""

import signal
import subprocess
import sys
from collections.abc import Callable, Mapping, Sequence
from pathlib import Path
from types import FrameType

# Signals that stop the launcher, which the listener gets instead: a terminate and a
# hangup, and Ctrl-Break where there is one.
STOPS = [
    getattr(signal, name)
    for name in ("SIGTERM", "SIGHUP", "SIGBREAK")
    if hasattr(signal, name)
]
# Ctrl-C.
INTERRUPT = signal.SIGINT
# On Windows the listener runs in its own console process group, so the console's Ctrl-C
# reaches only this launcher, which hands every stop on as a Ctrl-Break: the one event a
# process group can be sent and the listener can handle. Elsewhere it gets the signal
# itself.
if sys.platform == "win32":
    ISOLATED = subprocess.CREATE_NEW_PROCESS_GROUP
else:
    ISOLATED = 0

type Handler = Callable[[int, FrameType | None], object] | int | signal.Handlers | None


def run_forwarding(
    command: Sequence[str],
    directory: Path,
    environment: Mapping[str, str],
    *,
    forwarded: Sequence[int],
    ignored: Sequence[int] = (),
) -> int:
    """Run `command` and return its exit code, negative when a signal killed it.

    Each of `forwarded` that reaches this launcher is handed on, and each of `ignored`
    is left for the listener alone: a terminal sends Ctrl-C to the listener too, and
    this launcher's own `KeyboardInterrupt` would otherwise stop the listener before it
    had said what it did.
    """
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
        for number in forwarded:
            previous[number] = signal.signal(number, forward)
        for number in ignored:
            previous[number] = signal.signal(number, signal.SIG_IGN)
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
    return code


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
