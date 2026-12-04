import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path
from uuid import UUID

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host


@dataclass(frozen=True, slots=True)
class Watch:
    host: Host
    state: Path
    profile: Path
    listener: Path
    config: Path

    def call(self, *args: str, capture: bool = False) -> str:
        # `ensure` and `register` may start the runtime, which on Windows inherits every
        # inheritable handle the listener holds. Files, unlike pipes, let this call
        # return while the runtime stays.
        with (
            tempfile.TemporaryFile() as output,
            tempfile.TemporaryFile() as errors,
        ):
            result = subprocess.run(
                [
                    self.listener,
                    "--state",
                    self.state,
                    "--python",
                    sys.executable,
                    *args,
                ],
                stdin=subprocess.DEVNULL,
                stdout=output if capture else None,
                stderr=errors,
                check=False,
            )
            output.seek(0)
            errors.seek(0)
            stdout = output.read().decode("utf-8")
            stderr = errors.read().decode("utf-8")
        if result.returncode:
            raise TjenticError(stderr.strip() or "TJ listener exited.")
        return stdout

    def ensure(self) -> None:
        """Connect to the background runtime, starting it when none answers.

        A session runs without it when it can't be reached, and only its pull-request
        waits go unpolled until it can.
        """
        try:
            self.call("ensure", capture=True)
        except TjenticError as error:
            print(
                f"tj: the background runtime didn't answer as this build expects, "
                f"so pull-request waits may not be polled until it does: {error}",
                file=sys.stderr,
            )

    def tool_args(self, directory: Path, session: UUID | None = None) -> list[str]:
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
            "--config",
            str(self.config),
        ]
        if session is not None:
            args.extend(["--session", str(session)])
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
