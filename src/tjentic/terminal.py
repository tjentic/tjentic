import subprocess
import sys
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path

from tjentic.errors import TjenticError


@dataclass(frozen=True, slots=True)
class Kitty:
    socket: str
    window: str
    environment: Mapping[str, str]

    def open_tab(
        self, directory: Path, title: str, command: Sequence[str], handoff: str
    ) -> None:
        overrides: list[str] = []
        for name, value in self.environment.items():
            overrides.extend(("--env", f"{name}={value}"))
        launch = subprocess.run(
            [
                "kitten",
                "@",
                "--to",
                self.socket,
                "launch",
                "--type",
                "tab",
                "--match",
                f"window_id:{self.window}",
                "--tab-title",
                title,
                "--cwd",
                str(directory),
                *overrides,
                "--env",
                f"TJ_HANDOFF={handoff}",
                "--env",
                "CODEX_THREAD_ID",
                "--hold",
                *command,
            ],
            capture_output=True,
            text=True,
            check=False,
            timeout=10,
        )
        if launch.returncode or not launch.stdout.strip().isdecimal():
            raise TjenticError(
                launch.stderr.strip() or "Kitty could not open the recipient tab."
            )


def wait_for_key() -> None:
    """Keep what the tab shows on screen until a key is pressed.

    A tab TJ opens has no shell behind it, so it closes when its program exits.
    Nothing waits when there is no terminal to press a key on.
    """
    if not sys.stdin.isatty():
        return
    if sys.platform == "win32":
        import msvcrt

        print("Press any key to close this tab.", file=sys.stderr, flush=True)
        msvcrt.getwch()
    else:
        import termios
        import tty

        descriptor = sys.stdin.fileno()
        saved = termios.tcgetattr(descriptor)
        try:
            # Take single keys before saying so: setting the mode discards typed input.
            tty.setcbreak(descriptor)
            print("Press any key to close this tab.", file=sys.stderr, flush=True)
            sys.stdin.read(1)
        finally:
            termios.tcsetattr(descriptor, termios.TCSADRAIN, saved)
