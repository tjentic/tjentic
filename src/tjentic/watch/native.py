import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path
from uuid import UUID

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host

# Windows has no sessions. A new process group isolates Ctrl+C and Ctrl+Break, and a
# console of its own keeps a close of the user's console from reaching the process.
# `CREATE_NO_WINDOW` gives one without a window, which a `.cmd` shim needs.
DETACHED_CREATION: int = getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0) | getattr(
    subprocess, "CREATE_NO_WINDOW", 0
)


class ListenerTimeoutError(TjenticError):
    """The listener was killed for taking too long, so whether it finished what it was
    asked, such as recording a session, is unknown.
    """


@dataclass(frozen=True, slots=True)
class Watch:
    host: Host
    state: Path
    profile: Path
    listener: Path
    config: Path

    def call(
        self,
        *args: str,
        capture: bool = False,
        detached: bool = False,
        timeout: float | None = None,
    ) -> str:
        """Run the listener. `detached` starts it outside this process's terminal
        session, process group and, on Windows, console, so a hangup, terminate signal
        or console close doesn't kill it midway. It is killed if it takes more than
        `timeout` seconds.
        """
        # `ensure` and `register` may start the runtime, which on Windows inherits every
        # inheritable handle the listener holds. Files, unlike pipes, let this call
        # return while the runtime stays.
        with (
            tempfile.TemporaryFile() as output,
            tempfile.TemporaryFile() as errors,
        ):
            try:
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
                    start_new_session=detached,
                    creationflags=DETACHED_CREATION if detached else 0,
                    timeout=timeout,
                )
            except subprocess.TimeoutExpired as error:
                raise ListenerTimeoutError(
                    "TJ listener did not answer in time."
                ) from error
            output.seek(0)
            errors.seek(0)
            stdout = output.read().decode("utf-8")
            stderr = errors.read().decode("utf-8")
        if result.returncode:
            raise TjenticError(stderr.strip() or "TJ listener exited.")
        return stdout

    def ensure(self) -> None:
        """Connect to the background runtime, starting it when none answers.

        A session runs without it when that fails, whatever the cause. The warning gives
        the cause: the runtime, or the store or install later commands need too.
        """
        try:
            self.call("ensure", capture=True)
        except TjenticError as error:
            print(
                f"tj: tj-listener ensure failed, so pull-request waits may not be "
                f"polled until it succeeds: {error}",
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
