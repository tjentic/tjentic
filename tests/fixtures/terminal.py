"""A stand-in terminal and the launch inside it, for telling how a launch ended.

`terminal MODE NAME COMMAND...` takes the process name `NAME`, such as `kitty`, owns a
pseudo-terminal, as Kitty owns a tab, and runs `COMMAND` in a new session on it. Once a
line or the end of its input arrives, it hangs up: with `close` it closes the tab and
runs on until the session's processes are done, as Kitty does when one tab closes; with
`quit` it exits at once, as Kitty does when it quits.

`leader COMMAND...` takes the terminal and becomes `COMMAND`, so `COMMAND` leads the
session and the kernel sends it the hangup. `shell COMMAND...` takes the terminal and
runs `COMMAND` as a shell would, but passes no hangup on, so `COMMAND` sees only its
terminal hang up.

`launch LISTENER SETTLE LINGER CONDITION CLIENT` holds a lease as `tj claude` does,
through the stand-in `LISTENER`, running `CLIENT`, Python source, as its host. With a
`LINGER` above 0 seconds it writes `reaped` as soon as the host has exited, and `exited`
once the host's block of the lease is done, and stays in the lease that long, as
`tj codex` does while it binds a new thread. `CONDITION` is one of:

- `usual`, nothing unusual;
- `no-owner`, TJ can't look up the process that owns the terminal, as off Linux;
- `no-poll`, polling the terminal never reports a hangup, as on macOS;
- `early-terminate`, a terminate signal arrives as the lease starts, before the host;
- `thread-terminate`, a terminate signal arrives as the thread that confirms the host's
  start is made, which is after the host started.
- `asyncio`, the lease runs inside `asyncio.run`, as `tj codex`'s does.
"""

import asyncio
import contextlib
import fcntl
import os
import select
import signal
import subprocess
import sys
import termios
import time
from collections.abc import Iterator, Mapping
from pathlib import Path
from unittest import mock

import psutil

from tjentic.hosts.host import Host
from tjentic.sessions.lease import Lease, lease
from tjentic.watch.native import Watch

# A pseudo-terminal, a controlling terminal and a hangup are POSIX only. The tests that
# run this skip Windows, and there mypy checks nothing below this line.
assert sys.platform != "win32", "the stand-in terminal needs POSIX"


def terminal(mode: str, name: str, command: list[str]) -> int:
    Path("/proc/self/comm").write_text(name, encoding="utf-8")
    master, device = os.openpty()
    with subprocess.Popen(
        command, stdin=device, stdout=device, stderr=device, start_new_session=True
    ) as session:
        os.close(device)
        sys.stdin.readline()
        os.close(master)
        if mode == "quit":
            # Without waiting for the session, as a terminal that quits doesn't.
            os._exit(0)
        return session.wait()


def take_terminal() -> None:
    fcntl.ioctl(0, termios.TIOCSCTTY, 0)


def terminate(*_: object, **__: object) -> object:
    os.kill(os.getpid(), signal.SIGTERM)
    return mock.DEFAULT


@contextlib.contextmanager
def under(condition: str) -> Iterator[None]:
    with contextlib.ExitStack() as stack:
        if condition == "no-owner":
            stack.enter_context(
                mock.patch.object(
                    psutil.Process, "ppid", side_effect=psutil.AccessDenied
                )
            )
        elif condition == "no-poll":
            stack.enter_context(mock.patch.object(select, "POLLHUP", 0))
        elif condition == "early-terminate":
            stack.enter_context(
                mock.patch(
                    "tjentic.sessions.lease.Lease", side_effect=terminate, wraps=Lease
                )
            )
        elif condition == "thread-terminate":
            stack.enter_context(
                mock.patch(
                    "tjentic.sessions.lease.threading.Thread", side_effect=terminate
                )
            )
        yield


def launch(
    here: Path,
    environment: Mapping[str, str],
    listener: str,
    settle: str,
    linger: str,
    condition: str,
    client: str,
) -> int:
    watch = Watch(Host.CLAUDE, here, here, Path(listener), here)

    def leased() -> int:
        with (
            under(condition),
            lease(
                watch, None, environment, directory=here, settle=float(settle)
            ) as held,
        ):
            with held.terminal([sys.executable, "-c", client], environment) as process:
                status = process.wait()
                if float(linger) > 0:
                    (here / "reaped").write_text(str(status), encoding="utf-8")
            if float(linger) > 0:
                (here / "exited").write_text(str(status), encoding="utf-8")
                time.sleep(float(linger))
            return status

    async def in_loop() -> int:
        # Without awaiting, so only the client's exit ends the wait, not the loop
        # cancelling this task on a Ctrl+C.
        return leased()

    return asyncio.run(in_loop()) if condition == "asyncio" else leased()


def main() -> int:
    role, *arguments = sys.argv[1:]
    if role == "terminal":
        return terminal(arguments[0], arguments[1], arguments[2:])
    if role == "launch":
        listener, settle, linger, condition, client = arguments
        return launch(
            Path.cwd(), os.environ, listener, settle, linger, condition, client
        )
    take_terminal()
    if role == "leader":
        os.execv(arguments[0], arguments)
    signal.signal(signal.SIGHUP, signal.SIG_IGN)
    return subprocess.call(arguments)


if __name__ == "__main__":
    sys.exit(main())
