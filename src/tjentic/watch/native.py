import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path
from uuid import UUID

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host

# Windows has no sessions: a new process group is what its signals respect.
NEW_PROCESS_GROUP: int = getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0)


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
        session and group, so a hangup or terminate signal sent to them doesn't kill it
        midway. It is killed if it takes more than `timeout` seconds.
        """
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
                stdout=subprocess.PIPE if capture else None,
                stderr=subprocess.PIPE,
                text=True,
                encoding="utf-8",
                check=False,
                start_new_session=detached,
                creationflags=NEW_PROCESS_GROUP if detached else 0,
                timeout=timeout,
            )
        except subprocess.TimeoutExpired as error:
            raise ListenerTimeoutError("TJ listener did not answer in time.") from error
        if result.returncode:
            raise TjenticError(result.stderr.strip() or "TJ listener exited.")
        return result.stdout or ""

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
