import json
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path
from uuid import UUID

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.terminal import Kitty


@dataclass(frozen=True, slots=True)
class Watch:
    host: Host
    state: Path
    profile: Path
    listener: Path
    lanes: Path | None = None
    terminal: Kitty | None = None

    def call(self, *args: str, capture: bool = False) -> str:
        result = subprocess.run(
            [self.listener, "--state", self.state, "--python", sys.executable, *args],
            stdout=subprocess.PIPE if capture else None,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            check=False,
        )
        if result.returncode:
            raise TjenticError(result.stderr.strip() or "TJ listener exited.")
        return result.stdout or ""

    def tool_args(
        self,
        directory: Path,
        session: UUID | None = None,
        *,
        instructions: str | None = None,
    ) -> list[str]:
        args = [
            "-m",
            "tjentic.watch.tools",
            "--host",
            self.host.value,
            "--state",
            str(self.state),
            "--profile",
            str(self.profile),
            "--directory",
            str(directory),
            "--listener",
            str(self.listener),
        ]
        if self.lanes is not None:
            args.extend(["--lanes", str(self.lanes)])
        if self.terminal is not None:
            args.extend(
                [
                    "--terminal",
                    json.dumps(
                        {
                            **self.terminal.environment,
                            "KITTY_LISTEN_ON": self.terminal.socket,
                            "KITTY_WINDOW_ID": self.terminal.window,
                        }
                    ),
                ]
            )
        if session is not None:
            args.extend(["--session", str(session)])
        if instructions:
            args.extend(["--instructions", instructions])
        return args

    def register(self, session: UUID, directory: Path, item: str, issue: str) -> str:
        return self.call(
            "register",
            "--host",
            self.host,
            "--thread",
            str(session),
            "--profile",
            str(self.profile),
            "--directory",
            str(directory),
            "--item",
            item,
            "--issue",
            issue,
            capture=True,
        )
