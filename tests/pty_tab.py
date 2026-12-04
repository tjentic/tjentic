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
