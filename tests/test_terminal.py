import os
import subprocess
import sys
import time

import pytest
from fake_install import posix

HOLD = "from tjentic.terminal import wait_for_key; wait_for_key(); print('closed')"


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


@posix
@pytest.mark.parametrize("key", [b"x", b"\x1b", b"\x03"], ids=["key", "esc", "ctrl-c"])
def test_a_tab_keeps_its_error_on_screen_until_a_key_is_pressed(key: bytes) -> None:
    import pty

    # The tab's program has a pseudo-terminal for its terminal, as Kitty gives it.
    terminal, tab = pty.openpty()  # type: ignore[attr-defined,unused-ignore]
    try:
        with subprocess.Popen(
            [sys.executable, "-c", HOLD],
            stdin=tab,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        ) as program:
            assert program.stderr is not None
            assert program.stdout is not None
            assert "Press any key" in program.stderr.readline()
            assert program.poll() is None
            wait_until_keys_are_read_singly(terminal)
            os.write(terminal, key)
            assert program.wait(timeout=10) == 0
            assert program.stdout.read().strip() == "closed"
    finally:
        os.close(terminal)
        os.close(tab)


@pytest.mark.skipif(
    sys.platform == "win32", reason="Windows reports the null device as a terminal"
)
def test_nothing_waits_when_there_is_no_terminal_to_press_a_key_on() -> None:
    done = subprocess.run(
        [sys.executable, "-c", HOLD],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
        timeout=10,
        check=True,
    )
    assert done.stdout.strip() == "closed"
    assert done.stderr == ""
