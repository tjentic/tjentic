"""How a launch ends: each ending the launcher records, from what its process saw.

Each test runs a real launcher in a stand-in terminal that owns its pseudo-terminal,
with a stand-in client and stand-in `busctl` and `systemctl` on an otherwise empty
`PATH`.
"""

import os
import signal
import subprocess
import sys
import time
from collections.abc import Iterator
from dataclasses import dataclass
from pathlib import Path
from typing import Protocol

import pytest
from pty_tab import in_a_tab

pytestmark = pytest.mark.skipif(
    sys.platform != "linux", reason="hangups and logind are Linux's"
)

TERMINAL = Path(__file__).parent / "fixtures" / "terminal.py"
# Long enough for the stand-in terminal to show it runs on, short enough for a test.
SETTLE = 0.5

# A listener that answers `sessions open`, writes the ending `sessions end` records and
# keeps the name of each command it runs, failing the ones it is told to. The command
# `hold` waits, as on the store's lock, until the test releases it.
LISTENER = """#!{python}
import json, os, sys, time
from pathlib import Path
arguments = sys.argv[sys.argv.index("sessions") + 1 :]
with Path({calls!r}).open("a") as calls:
    # An ending that carries the start of its client is told from one that does not.
    # And one that carries when the client exited, from one that does not.
    started = arguments[0] == "end" and "--client-started-at" in arguments
    exited = arguments[0] == "end" and "--ended-at" in arguments
    calls.write(
        arguments[0] + (":started" if started else "") + (":exited" if exited else "")
        + "\\n"
    )
if arguments[0] in {refuses!r}:
    sys.exit("TJ listener refused.")
if arguments[0] in {blocks!r}:
    time.sleep(8)
if arguments[0] == {hold!r}:
    Path({ending!r} + "-held").write_text(str(os.getppid()), encoding="utf-8")
    while not Path({ending!r} + "-released").exists():
        time.sleep(0.05)
if arguments[0] == "open":
    print(json.dumps({{"directory": os.getcwd()}}))
elif arguments[0] == "end":
    Path({ending!r}).write_text(
        arguments[arguments.index("--reason") + 1], encoding="utf-8"
    )
"""

# logind's and systemd's answers when nothing is stopping.
CALM = {
    "PreparingForShutdown": "b false",
    "State": 's "active"',
    "is-system-running": "running",
}

ANSWER = """#!{python}
import sys
answers = {answers!r}
for argument in sys.argv[1:]:
    if argument in answers:
        print(answers[argument])
"""

# Stand-in clients. Each first records that it started, and its launcher's process ID.
STARTED = "import os, sys; open({marker!r}, 'w').write(str(os.getppid())); "
QUITS = STARTED + "sys.exit(0)"
FAILS = STARTED + "sys.exit(3)"
KILLED = STARTED + "import signal; os.kill(os.getpid(), signal.SIGKILL)"
RUNS = STARTED + "import time; time.sleep(60)"
# Runs past the few seconds after which a client counts as started, then quits.
LINGERS = STARTED + "import time; time.sleep(4.5)"
# Quits soon after the 3 seconds, while the record of the start is still being made.
QUITS_SOON = STARTED + "import time; time.sleep(3.5)"
# As Claude Code does once it reads the terminal in raw mode, where Ctrl+C is a key.
IGNORES_CTRL_C = (
    "import signal; signal.signal(signal.SIGINT, signal.SIG_IGN); "
    + STARTED
    + "import time; time.sleep(60)"
)
# As Claude Code does, exit with status 0 once the terminal hangs up.
EXITS_ON_HANGUP = (
    STARTED + "import select; p = select.poll(); p.register(0, 0)\n"
    "while not any(e & select.POLLHUP for _, e in p.poll(100)): pass\n"
    "sys.exit(0)"
)


def wait_for(path: Path) -> str:
    """The text written to `path`, waiting up to about 20 seconds for it."""
    for _ in range(400):
        if path.exists() and (text := path.read_text(encoding="utf-8")):
            return text
        time.sleep(0.05)
    raise AssertionError(f"{path.name} never appeared")


@dataclass
class Launch:
    """A launcher started in a stand-in terminal."""

    terminal: subprocess.Popen[bytes]
    marker: Path
    ending: Path
    calls: Path

    def commands(self) -> list[str]:
        """The commands the listener ran so far."""
        return self.calls.read_text(encoding="utf-8").split()

    @property
    def launcher(self) -> int:
        return int(wait_for(self.marker))

    def hang_up(self) -> None:
        """Close the tab, or quit the terminal, by its mode."""
        assert self.terminal.stdin is not None
        self.terminal.stdin.close()

    def recorded(self) -> str:
        return wait_for(self.ending)

    def held(self) -> int:
        """The launcher's process ID, once the listener holds the command."""
        return int(wait_for(self.ending.with_name("ending-held")))

    def release(self) -> None:
        self.ending.with_name("ending-released").touch()


class Start(Protocol):
    def __call__(
        self,
        client: str,
        *,
        mode: str = ...,
        name: str = ...,
        linger: float = ...,
        settle: float = ...,
        condition: str = ...,
        role: str = ...,
        answers: dict[str, str] | None = ...,
        missing: tuple[str, ...] = ...,
        refuses: tuple[str, ...] = ...,
        blocks: tuple[str, ...] = ...,
        pause: float = ...,
        hold: str = ...,
    ) -> Launch: ...


@pytest.fixture
def launch(tmp_path: Path) -> Iterator[Start]:
    started: list[subprocess.Popen[bytes]] = []

    def start(
        client: str,
        *,
        mode: str = "close",
        name: str = "kitty",
        linger: float = 0,
        settle: float = SETTLE,
        condition: str = "usual",
        role: str = "leader",
        answers: dict[str, str] | None = None,
        missing: tuple[str, ...] = (),
        refuses: tuple[str, ...] = (),
        blocks: tuple[str, ...] = (),
        pause: float = 0,
        hold: str = "",
    ) -> Launch:
        marker, ending = tmp_path / "started", tmp_path / "ending"
        calls = tmp_path / "calls"
        tools = tmp_path / "bin"
        tools.mkdir()
        listener = tools / "tj-listener"
        listener.write_text(
            LISTENER.format(
                python=sys.executable,
                ending=str(ending),
                calls=str(calls),
                refuses=refuses,
                blocks=blocks,
                pause=pause,
                hold=hold,
            ),
            encoding="utf-8",
        )
        for command in ("busctl", "systemctl"):
            if command not in missing:
                (tools / command).write_text(
                    ANSWER.format(python=sys.executable, answers=answers or CALM),
                    encoding="utf-8",
                )
        for tool in tools.iterdir():
            tool.chmod(0o755)
        # Only the stand-in tools are on `PATH`; everything else runs by full path.
        environment = {"PATH": str(tools)}
        terminal = subprocess.Popen(
            [
                sys.executable,
                TERMINAL,
                "terminal",
                mode,
                name,
                sys.executable,
                TERMINAL,
                role,
                sys.executable,
                TERMINAL,
                "launch",
                str(listener),
                str(settle),
                str(linger),
                condition,
                client.format(marker=str(marker)),
            ],
            stdin=subprocess.PIPE,
            cwd=tmp_path,
            env=environment,
        )
        started.append(terminal)
        running = Launch(terminal, marker, ending, calls)
        if condition not in {"early-terminate", "thread-terminate"} and hold != "open":
            wait_for(marker)
        return running

    yield start
    for terminal in started:
        if terminal.stdin is not None and not terminal.stdin.closed:
            terminal.stdin.close()
        try:
            terminal.wait(timeout=20)
        except subprocess.TimeoutExpired:
            terminal.kill()
            terminal.wait()


def test_quit_ends_with_quit(launch: Start) -> None:
    assert launch(QUITS).recorded() == "quit"


def test_the_launch_marks_its_client_started_once_it_has_run_on_and_before_it_ends(
    launch: Start,
) -> None:
    running = launch(LINGERS)
    assert running.recorded() == "quit"
    assert running.commands() == ["open", "started", "end:exited"]


@pytest.mark.parametrize("client", [QUITS, FAILS], ids=["quits", "fails"])
def test_a_client_that_exits_at_once_is_ended_when_it_exited_and_never_confirmed(
    launch: Start, client: str
) -> None:
    # It was started, and ran for less than the few seconds that confirm it as running:
    # the ending carries when it exited, and no start is recorded.
    running = launch(client)
    running.recorded()
    assert running.commands() == ["open", "end:exited"]


def test_a_client_that_was_never_started_is_not_marked_started(
    launch: Start,
) -> None:
    running = launch(RUNS, condition="early-terminate")
    assert running.recorded() == "not-started"
    assert running.commands() == ["open", "end"]


def test_a_hangup_while_the_start_is_being_recorded_does_not_change_a_clean_quit(
    launch: Start,
) -> None:
    # The client quit, and the store is slow to take the record of its start. The tab
    # then closes: what was seen as the client quit is what ends the launch.
    running = launch(QUITS_SOON, linger=10, blocks=("started",))
    wait_for(running.marker.parent / "reaped")
    # Past the moment the exit is seen, and within the second the lease waits for the
    # record.
    time.sleep(0.3)
    running.hang_up()
    assert running.recorded() == "quit"


def test_a_failure_to_record_the_start_leaves_the_client_running(
    launch: Start,
) -> None:
    running = launch(LINGERS, refuses=("started",))
    # The client was not ended for it: it ran on and quit by itself.
    assert running.recorded() == "quit"
    assert running.commands() == ["open", "started", "end:exited"]


def test_a_hangup_after_the_client_quit_still_ends_quit(launch: Start) -> None:
    # The launcher stays in the lease after its client exits, as `tj codex` does while
    # it binds a new thread, and the tab closes then.
    running = launch(QUITS, linger=10)
    wait_for(running.marker.parent / "exited")
    running.hang_up()
    assert running.recorded() == "quit"


def test_hangup_with_the_terminal_running_ends_tab_closed(launch: Start) -> None:
    running = launch(RUNS)
    running.hang_up()
    assert running.recorded() == "tab-closed"


@pytest.mark.parametrize("condition", ["usual", "no-poll"])
def test_client_exiting_zero_on_hangup_ends_tab_closed(
    launch: Start, condition: str
) -> None:
    # The launcher gets no hangup signal: only its terminal reports the hangup, without
    # a poll that says so too, as on macOS.
    running = launch(EXITS_ON_HANGUP, role="shell", condition=condition)
    running.hang_up()
    assert running.recorded() == "tab-closed"


def test_a_hangup_signal_with_the_tab_still_open_ends_hangup(launch: Start) -> None:
    # As when the shell leading the tab crashes, or someone runs `kill -HUP`.
    running = launch(RUNS)
    if sys.platform == "linux":  # Always, as the module skips others; mypy needs it.
        os.kill(running.launcher, signal.SIGHUP)
    assert running.recorded() == "hangup"


def test_hangup_when_the_terminal_exits_ends_hangup(launch: Start) -> None:
    running = launch(RUNS, mode="quit")
    running.hang_up()
    assert running.recorded() == "hangup"


@pytest.mark.parametrize(
    ("client", "role"),
    [(RUNS, "leader"), (EXITS_ON_HANGUP, "shell")],
    ids=["signalled", "client-exits-zero"],
)
def test_hangup_in_a_terminal_other_than_kitty_ends_hangup(
    launch: Start, client: str, role: str
) -> None:
    # As under `systemd-run --pty`, whose systemd outlives the terminal. A client that
    # exits 0 on the hangup is still `hangup`, not `quit`: TJ watches the terminal even
    # without knowing its owner.
    running = launch(client, name="systemd", role=role)
    running.hang_up()
    assert running.recorded() == "hangup"


@pytest.mark.parametrize(
    ("client", "role"),
    [(RUNS, "leader"), (EXITS_ON_HANGUP, "shell")],
    ids=["signalled", "client-exits-zero"],
)
def test_hangup_without_the_owner_lookup_ends_hangup(
    launch: Start, client: str, role: str
) -> None:
    # As on macOS: TJ polls the terminal but can't look up the Kitty that owns it.
    running = launch(client, role=role, condition="no-owner")
    running.hang_up()
    assert running.recorded() == "hangup"


def test_a_terminate_during_the_wait_after_a_hangup_ends_terminated(
    launch: Start,
) -> None:
    # As when a shutdown hangs up first and terminates next.
    running = launch(RUNS, settle=10)
    launcher = running.launcher
    running.hang_up()
    time.sleep(1)  # The launcher has the hangup and waits on the terminal.
    os.kill(launcher, signal.SIGTERM)
    assert running.recorded() == "terminated"


@pytest.mark.parametrize(
    "stopping",
    [
        {"PreparingForShutdown": "b true"},
        {"State": 's "closing"'},
        {"is-system-running": "stopping"},
    ],
    ids=["shutdown", "logout", "systemd-stopping"],
)
def test_hangup_while_the_system_or_login_session_stops_ends_hangup(
    launch: Start, stopping: dict[str, str]
) -> None:
    running = launch(RUNS, answers=CALM | stopping)
    running.hang_up()
    assert running.recorded() == "hangup"


@pytest.mark.parametrize("missing", ["busctl", "systemctl"])
def test_hangup_that_logind_or_systemd_cannot_confirm_ends_hangup(
    launch: Start, missing: str
) -> None:
    running = launch(RUNS, missing=(missing,))
    running.hang_up()
    assert running.recorded() == "hangup"


def test_terminate_ends_terminated(launch: Start) -> None:
    running = launch(RUNS)
    os.kill(running.launcher, signal.SIGTERM)
    assert running.recorded() == "terminated"


def press(launcher: int, signum: int = signal.SIGINT) -> None:
    """Send `signum` as the terminal does, to its foreground process group: the
    launcher and every process it started there. A Ctrl+C sends `SIGINT`, a closed tab
    `SIGHUP`.
    """
    if sys.platform == "linux":  # Always, as the module skips others; mypy needs it.
        os.killpg(os.getpgid(launcher), signum)


def ctrl_c(running: Launch) -> None:
    press(running.launcher)


@pytest.mark.parametrize(
    ("client", "condition"),
    [(RUNS, "usual"), (IGNORES_CTRL_C, "usual"), (RUNS, "asyncio")],
    ids=["client-starting", "client-running", "client-starting-in-asyncio"],
)
def test_ctrl_c_in_the_terminal_ends_terminated(
    launch: Start, client: str, condition: str
) -> None:
    # A starting client dies of it, maybe before TJ stops it; a running one ignores it
    # and TJ stops it. Either way the client didn't crash. In `asyncio.run` the stand-in
    # launcher waits without awaiting, so only a client that dies ends its wait.
    running = launch(client, condition=condition)
    ctrl_c(running)
    assert running.recorded() == "terminated"


@pytest.mark.parametrize("condition", ["usual", "asyncio"])
def test_a_second_ctrl_c_while_the_ending_is_recorded_leaves_it_recorded(
    launch: Start, condition: str
) -> None:
    running = launch(RUNS, condition=condition, hold="end")
    ctrl_c(running)
    running.held()
    ctrl_c(running)
    running.release()
    assert running.recorded() == "terminated"


def test_terminate_as_the_confirming_thread_starts_still_stops_the_client(
    launch: Start,
) -> None:
    # The client runs for a minute: the launch ends only because it was stopped.
    running = launch(RUNS, condition="thread-terminate")
    assert running.recorded() == "terminated"


def test_a_hangup_while_the_ending_is_recorded_leaves_it_recorded(
    launch: Start,
) -> None:
    # As when you quit the client and close the tab while the store is busy.
    running = launch(QUITS, hold="end")
    press(running.held(), signal.Signals["SIGHUP"])
    running.release()
    assert running.recorded() == "quit"


@pytest.mark.parametrize("name", ["SIGHUP", "SIGTERM"])
def test_a_signal_while_the_launch_opens_ends_not_started(
    launch: Start, name: str
) -> None:
    running = launch(RUNS, hold="open")
    press(running.held(), signal.Signals[name])
    running.release()
    assert running.recorded() == "not-started"


def test_terminate_as_the_lease_starts_ends_not_started(launch: Start) -> None:
    assert launch(RUNS, condition="early-terminate").recorded() == "not-started"


@pytest.mark.parametrize("client", [FAILS, KILLED])
def test_crash_ends_crashed(launch: Start, client: str) -> None:
    assert launch(client).recorded() == "crashed"


@pytest.mark.parametrize(
    ("client", "asks"),
    [
        ("import sys; sys.exit(0)", True),
        ("import time; time.sleep(4.5)", False),
    ],
    ids=["exits-at-once", "runs-past-the-window"],
)
def test_a_tab_waits_for_a_key_when_its_client_quit_before_it_was_confirmed_running(
    client: str, asks: bool, tmp_path: Path
) -> None:
    listener = tmp_path / "tj-listener"
    listener.write_text(
        f"#!{sys.executable}\n"
        "import json, os, sys\n"
        "arguments = sys.argv[sys.argv.index('sessions') + 1 :]\n"
        "if arguments[0] == 'open':\n"
        "    print(json.dumps({'directory': os.getcwd()}))\n",
        encoding="utf-8",
    )
    listener.chmod(0o755)
    code = (
        "import os, sys\n"
        "from pathlib import Path\n"
        "from tjentic.hosts.host import Host\n"
        "from tjentic.sessions.lease import lease\n"
        "from tjentic.watch.native import Watch\n"
        f"here = Path({str(tmp_path)!r})\n"
        f"watch = Watch(Host.CLAUDE, here, here, Path({str(listener)!r}), here)\n"
        "with lease(watch, None, os.environ, directory=here, pause=True) as held:\n"
        "    with held.terminal(\n"
        f"        [sys.executable, '-c', {client!r}], os.environ\n"
        "    ) as run:\n"
        "        status = run.wait()\n"
        "sys.exit(status)\n"
    )
    status, _, asked = in_a_tab(code, b"x", tmp_path)
    assert status == 0
    assert asked is asks
