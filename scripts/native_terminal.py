"""Exercise the installed TJ launchers in disposable native terminals."""

from collections.abc import Callable
from pathlib import Path
from threading import Event

import pexpect
from native_hosts.registry import Fixture

type BeforeSubmit = Callable[[pexpect.spawn[str]], None]


def _terminal(
    host: Fixture,
    project: Path,
    env: dict[str, str],
    command: tuple[str, ...] | None = None,
) -> pexpect.spawn[str]:
    executable, *args = command or ("tj", host.name)
    return pexpect.spawn(
        executable,
        args,
        cwd=str(project),
        env=env,
        encoding="utf-8",
        timeout=30,
        dimensions=(50, 150),
    )


def submit(
    host: Fixture,
    project: Path,
    env: dict[str, str],
    prompt: str,
    received: Event,
    *,
    command: tuple[str, ...] | None = None,
    before_submit: BeforeSubmit | None = None,
) -> None:
    with _terminal(host, project, env, command) as terminal:
        terminal.expect_exact(host.prompt_marker)
        if before_submit:
            before_submit(terminal)
        terminal.send(prompt)
        terminal.expect_exact(prompt.split()[-1])
        terminal.send("\r")
        if not received.wait(timeout=30):
            raise AssertionError(f"tj {host.name} sent no user request from {project}")
        terminal.sendcontrol("d")
        try:
            terminal.expect(pexpect.EOF, timeout=2)
        except pexpect.TIMEOUT:
            terminal.close(force=True)


def expect_refusal(
    host: Fixture, project: Path, env: dict[str, str], error: str
) -> None:
    with _terminal(host, project, env) as terminal:
        terminal.expect_exact(error.strip())
        terminal.expect(pexpect.EOF)
        terminal.close()
        if not terminal.exitstatus:
            raise AssertionError(
                f"tj {host.name} accepted the blocked launch in {project}"
            )
