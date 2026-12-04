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

`launch LISTENER SETTLE CLIENT` holds a lease as `tj claude` does, through the stand-in
`LISTENER`, running `CLIENT`, Python source, as its host.
"""

import fcntl
import os
import signal
import subprocess
import sys
import termios
from collections.abc import Mapping
from pathlib import Path

from tjentic.hosts.host import Host
from tjentic.sessions.lease import lease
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


def launch(
    here: Path, environment: Mapping[str, str], listener: str, settle: str, client: str
) -> int:
    watch = Watch(Host.CLAUDE, here, here, Path(listener), here)
    with (
        lease(watch, None, environment, directory=here, settle=float(settle)) as held,
        held.terminal([sys.executable, "-c", client], environment) as process,
    ):
        return process.wait()


def main() -> int:
    role, *arguments = sys.argv[1:]
    if role == "terminal":
        return terminal(arguments[0], arguments[1], arguments[2:])
    if role == "launch":
        listener, settle, client = arguments
        return launch(Path.cwd(), os.environ, listener, settle, client)
    take_terminal()
    if role == "leader":
        os.execv(arguments[0], arguments)
    signal.signal(signal.SIGHUP, signal.SIG_IGN)
    return subprocess.call(arguments)


if __name__ == "__main__":
    sys.exit(main())
