"""A program run with a pseudo-terminal for its terminal, as Kitty gives a tab."""

import os
import subprocess
import sys
import time
from pathlib import Path


def wait_until_keys_are_read_singly(terminal: int) -> None:
    """Wait until the program has left line mode, when a key it reads is not lost to the
    line discipline, and not before: the prompt is printed first.
    """
    import termios

    for _ in range(400):
        flags = termios.tcgetattr(terminal)[3]  # type: ignore[attr-defined,unused-ignore]
        if not flags & termios.ICANON:  # type: ignore[attr-defined,unused-ignore]
            return
        time.sleep(0.025)
    raise AssertionError("the program never left line mode")


def in_a_tab(code: str, key: bytes | None, cwd: Path) -> tuple[int, str, bool]:
    """Run `code` with a pseudo-terminal for its terminal, as Kitty gives a tab. Press
    `key` once it has asked for one, if it does. Returns its status, what it wrote to
    standard error and whether it asked for a key.
    """
    import pty

    terminal, tab = pty.openpty()  # type: ignore[attr-defined,unused-ignore]
    try:
        with subprocess.Popen(
            [sys.executable, "-c", code],
            stdin=tab,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            text=True,
            cwd=cwd,
        ) as program:
            assert program.stderr is not None
            written = ""
            asked = False
            for line in program.stderr:
                written += line
                if "Press any key" in line:
                    asked = True
                    break
            if asked and key is not None:
                wait_until_keys_are_read_singly(terminal)
                os.write(terminal, key)
            written += program.stderr.read()
            return program.wait(timeout=20), written, asked
    finally:
        os.close(terminal)
        os.close(tab)


def interrupted_in_a_terminal(code: str, ready: Path, cwd: Path) -> tuple[int, str]:
    """Run `code` as the foreground program of a terminal of its own, and type Ctrl-C
    once `ready` is written. Returns its status and what it showed. The terminal sends
    the interrupt to every program in the foreground, as a user's does.
    """
    import pty
    import select

    master, slave = pty.openpty()  # type: ignore[attr-defined,unused-ignore]
    # The program takes the terminal for its own, as a login shell's child does.
    own = "import fcntl, termios\nfcntl.ioctl(0, termios.TIOCSCTTY, 0)\n"
    shown = b""
    try:
        with subprocess.Popen(
            [sys.executable, "-c", own + code],
            stdin=slave,
            stdout=slave,
            stderr=slave,
            cwd=cwd,
            start_new_session=True,
        ) as program:
            for _ in range(600):
                if ready.exists():
                    break
                time.sleep(0.05)
            else:
                raise AssertionError("the program never became ready")
            os.write(master, b"\x03")
            for _ in range(600):
                if select.select([master], [], [], 0.05)[0]:
                    try:
                        chunk = os.read(master, 4096)
                    except OSError:
                        break
                    if not chunk:
                        break
                    shown += chunk
                if program.poll() is not None:
                    break
            return program.wait(timeout=20), shown.decode(errors="replace")
    finally:
        os.close(master)
        os.close(slave)
