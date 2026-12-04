# /// script
# requires-python = ">=3.14"
# dependencies = ["pexpect==4.9.0"]
# ///
"""Prove recovery from the installed tj after every process stops, as at shutdown.

Two Codex sessions and one Claude session start in different directories: one Codex
through `tj codex`, the other Codex and Claude natively without TJ or a tracker item.
Every process is then killed. From an unrelated directory, `tj recover` must find each
one and resume it in the directory where it ran, through the managed launcher: the
resumed host's first request carries TJ's workflow tool, its TJ identity and the
project's selected standards. Duplicate, concurrent, native-open, missing-directory and
untrusted-directory resumes are refused or left to the native host's own trust prompt.
"""

import contextlib
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from collections.abc import Iterator
from dataclasses import dataclass
from pathlib import Path
from uuid import uuid4

import pexpect
from native_hosts.installation import refuse_tracking_tj
from native_hosts.process import run
from native_hosts.registry import Client, Fixture
from native_project_switches import retire_selection
from verify_native_startup import (
    Capture,
    is_user_request,
    occurrences,
    publisher_reference,
)

TOOL = "watch_pull_request"
IDENTITY = {
    Client.CLAUDE: "tj handoff opens work in a tab of its own:",
    Client.CODEX: "This TJ-enabled terminal supports task handoff",
}
TRUST = re.compile(r"[Dd]o you trust|[Tt]rust (the|this) (files|folder|directory)")


@dataclass(frozen=True, slots=True)
class Session:
    host: Fixture
    id: str
    directory: Path
    selected: bool


def spawn(
    command: str,
    args: list[str],
    cwd: Path,
    env: dict[str, str],
    logs: Path | None,
) -> pexpect.spawn[str]:
    terminal = pexpect.spawn(
        command,
        args,
        cwd=str(cwd),
        env=env,
        encoding="utf-8",
        timeout=60,
        dimensions=(50, 150),
    )
    if logs is not None:
        name = f"{len(list(logs.iterdir())):02d}-{Path(command).name}.log"
        terminal.logfile_read = (logs / name).open("w", encoding="utf-8")
    return terminal


def ask(
    terminal: pexpect.spawn[str],
    host: Fixture,
    server: Capture,
    words: str,
    *,
    ready: bool = False,
    immediate: bool = False,
) -> object:
    """Submit a prompt at the host's input and return its first model request."""
    if not ready:
        terminal.expect_exact(host.prompt_marker, timeout=90)
    server.requests.clear()
    server.field = host.messages_field
    server.prompt = f"{words} {uuid4().hex}"
    server.first = None
    server.received.clear()
    terminal.send(server.prompt)
    terminal.expect_exact(server.prompt.split()[-1])
    # Codex reads a keypress right after fast typing as part of a paste; Enter again.
    for attempt in range(3):
        if attempt or not immediate:
            time.sleep(1)
        terminal.send("\r")
        if server.received.wait(timeout=20):
            return main_request(server)
    if not server.received.wait(timeout=20):
        raise AssertionError(
            f"{host.name} sent no request for {words!r}: {terminal.before}"
        )
    return server.first


def main_request(server: Capture) -> object:
    """The agent's own turn; hosts also send side requests, quoting it."""
    time.sleep(3)
    turns = [
        packet
        for packet in list(server.requests)
        if is_user_request(packet, server.field, server.prompt)
        and isinstance(packet, dict)
        and packet.get("tools")
    ]
    return turns[0] if turns else server.first


def await_prompt_or_trust(
    terminal: pexpect.spawn[str],
    host: Fixture,
    profile: Path,
) -> bool:
    """Wait for the host's input; accept a native trust prompt as the developer would.

    Returns whether the native host asked. TJ must not have written the trust record.
    """
    before = profile.read_bytes() if profile.exists() else b""
    index = terminal.expect([re.escape(host.prompt_marker), TRUST], timeout=90)
    if index == 0:
        return False
    after = profile.read_bytes() if profile.exists() else b""
    if after != before:
        raise AssertionError(f"TJ changed {profile} before {host.name} asked for trust")
    terminal.send("\r")
    terminal.expect_exact(host.prompt_marker, timeout=90)
    return True


def leave(terminal: pexpect.spawn[str]) -> None:
    for _ in range(3):
        if not terminal.isalive():
            return
        terminal.sendcontrol("d")
        try:
            terminal.expect(pexpect.EOF, timeout=5)
        except pexpect.TIMEOUT:
            continue
    terminal.close(force=True)


def hang_up(terminal: pexpect.spawn[str], timeout: float = 30) -> None:
    """Close a tab as a terminal emulator does: hang up its pseudo-terminal, sending no
    signal of its own, and wait for the launcher to record its ending and exit.

    pexpect's `close` follows the hangup with `SIGINT` and gives up within a second,
    while TJ's launcher waits 3 seconds after a hangup to tell a closed tab from a stop.
    """
    terminal.ptyproc.fileobj.close()
    deadline = time.monotonic() + timeout
    while terminal.isalive():
        if time.monotonic() > deadline:
            raise AssertionError("the launcher did not exit after its tab closed")
        time.sleep(0.1)
    terminal.ptyproc.closed = True
    terminal.closed = True


# Stand-in `busctl` and `systemctl` that say nothing is stopping, as logind and systemd
# do in a desktop session but can't for a script on a CI runner.
CALM = """#!{python}
import sys
answers = {{
    "PreparingForShutdown": "b false",
    "State": 's "active"',
    "is-system-running": "running",
}}
for argument in sys.argv[1:]:
    if argument in answers:
        print(answers[argument])
"""


@contextlib.contextmanager
def in_kitty(env: dict[str, str], tools: Path) -> Iterator[dict[str, str]]:
    """The environment for a tab opened as Kitty opens one, so closing it can be told
    from a stop.

    pexpect makes each tab's command lead its own session, with this script as its
    parent, so TJ takes this script for the tab's terminal. Meanwhile it takes Kitty's
    process name, the one terminal TJ trusts, and logind and systemd answer through
    stand-ins on `PATH` that nothing is stopping.
    """
    tools.mkdir(parents=True, exist_ok=True)
    for name in ("busctl", "systemctl"):
        stand_in = tools / name
        stand_in.write_text(CALM.format(python=sys.executable), encoding="utf-8")
        stand_in.chmod(0o755)
    comm = Path("/proc/self/comm")
    name = comm.read_text(encoding="utf-8").strip()
    comm.write_text("kitty", encoding="utf-8")
    try:
        yield env | {"PATH": os.pathsep.join([str(tools), env["PATH"]])}
    finally:
        comm.write_text(name, encoding="utf-8")


def ending(cwd: Path, env: dict[str, str], session: str, timeout: float = 30) -> str:
    """The ending TJ recorded for `session`'s launch, once it has recorded one."""
    deadline = time.monotonic() + timeout
    while True:
        shown = tj(cwd, env, "sessions", "show", session)
        if not shown.returncode:
            recorded = json.loads(shown.stdout)["session"]["end_reason"]
            if recorded is not None:
                return str(recorded)
        if time.monotonic() > deadline:
            raise AssertionError(f"no ending recorded for {session}: {shown}")
        time.sleep(0.5)


def shutdown(terminals: list[pexpect.spawn[str]], env: dict[str, str]) -> None:
    """Kill every process without letting TJ or the hosts record an orderly exit."""
    for terminal in terminals:
        with contextlib.suppress(ProcessLookupError):
            os.killpg(os.getpgid(terminal.pid), signal.SIGKILL)
        terminal.close(force=True)
    stop_codex_daemon(Path(env["CODEX_HOME"]))


def stop_codex_daemon(codex_home: Path) -> None:
    """Stop the profile's app-server daemon and helpers, as a shutdown would."""
    owned = []
    for entry in Path("/proc").iterdir():
        if not entry.name.isdecimal():
            continue
        with contextlib.suppress(OSError):
            program = (entry / "cmdline").read_bytes().split(b"\0")[0].decode()
            if program.startswith(str(codex_home)):
                owned.append(int(entry.name))
    for pid in owned:
        with contextlib.suppress(ProcessLookupError):
            os.kill(pid, signal.SIGKILL)
    deadline = time.monotonic() + 10
    while any(Path(f"/proc/{pid}").exists() for pid in owned):
        if time.monotonic() > deadline:
            raise AssertionError(
                f"Codex daemon processes {owned} survived the shutdown"
            )
        time.sleep(0.1)


def tj(cwd: Path, env: dict[str, str], *args: str) -> subprocess.CompletedProcess[str]:
    return run(cwd, env, "tj", *args, check=False)


def check_resumed(
    session: Session,
    packet: object,
    rules: dict[str, str],
    env: dict[str, str],
    elsewhere: Path,
    logs: Path | None,
) -> None:
    host = session.host
    if logs is not None:
        record = logs / f"request-{host.name}-{session.id}.json"
        record.write_text(json.dumps(packet, indent=1), encoding="utf-8")
    if not occurrences(packet, str(session.directory)):
        raise AssertionError(
            f"{host.name} {session.id} did not run in {session.directory}"
        )
    if occurrences(packet, str(elsewhere)):
        raise AssertionError(f"{host.name} {session.id} saw the caller's directory")
    if not occurrences(packet, TOOL):
        raise AssertionError(f"{host.name} {session.id} has no TJ workflow tool")
    if not occurrences(packet, IDENTITY[Client(host.name)]):
        raise AssertionError(f"{host.name} {session.id} has no TJ identity")
    counts = {name: occurrences(packet, rule) for name, rule in rules.items()}
    if session.selected and not all(counts.values()):
        raise AssertionError(
            f"{host.name} {session.id} missed selected standards {counts}"
        )
    if not session.selected and any(counts.values()):
        raise AssertionError(
            f"{host.name} {session.id} received unselected standards {counts}"
        )
    shown = json.loads(
        tj(elsewhere, env, "sessions", "show", f"{host.name}:{session.id}").stdout
    )
    if shown["session"]["cwd"] != str(session.directory):
        raise AssertionError(
            f"store recorded {shown['session']['cwd']} for {session.id}"
        )
    print(
        f"resumed {host.name} {session.id} in {session.directory}: tool, identity, "
        f"{sum(1 for c in counts.values() if c)}/{len(counts)} selected standards"
    )


def new_id(listing: list[dict[str, object]], known: set[str], host: str) -> str:
    fresh = [
        row["id"]
        for row in listing
        if row["provider"] == host and row["id"] not in known
    ]
    if len(fresh) != 1:
        raise AssertionError(f"expected one new {host} session, found {fresh}")
    return str(fresh[0])


def listing(cwd: Path, env: dict[str, str], *args: str) -> list[dict[str, object]]:
    result = tj(cwd, env, "recover", "--json", *args)
    if result.returncode:
        raise AssertionError(f"tj recover failed: {result.stderr}")
    return json.loads(result.stdout)


def verify(
    root: Path, temp: Path, server: Capture, search_path: str, logs: Path | None
) -> None:
    home = temp / "user"

    def open_terminal(
        command: str, args: list[str], cwd: Path, env: dict[str, str]
    ) -> pexpect.spawn[str]:
        return spawn(command, args, cwd, env, logs)

    url = f"http://127.0.0.1:{server.server_port}"
    env = {
        "HOME": str(home),
        "TMPDIR": str(temp),
        "PATH": search_path,
        "LANG": "C.UTF-8",
        "TERM": "xterm-256color",
        "GIT_TERMINAL_PROMPT": "0",
        "GIT_CONFIG_NOSYSTEM": "1",
    }
    codex, claude = Client.CODEX.fixture(), Client.CLAUDE.fixture()
    for host in (codex, claude):
        host.configure(home, url, env)
    # A linked worktree of this checkout selects its standards publishers.
    source, project = temp / "primary", temp / "linked"
    revision = run(root, env, "git", "rev-parse", "HEAD").stdout.strip()
    run(
        temp,
        env,
        "git",
        "clone",
        "-c",
        "core.symlinks=false",
        "--quiet",
        "--no-hardlinks",
        str(root),
        str(source),
    )
    run(
        source,
        env,
        "git",
        "worktree",
        "add",
        "--quiet",
        "--detach",
        str(project),
        revision,
    )
    # A second linked worktree gives the Claude session its own directory.
    billing = temp / "billing"
    run(
        source,
        env,
        "git",
        "worktree",
        "add",
        "--quiet",
        "--detach",
        str(billing),
        revision,
    )
    # A third whose own settings name only retired plugins, as old folders do.
    old = temp / "old"
    run(source, env, "git", "worktree", "add", "-q", "--detach", str(old), revision)
    retire_selection(old, env)
    inventory, elsewhere, scratch = (
        temp / "inventory",
        temp / "elsewhere",
        temp / "scratch",
    )
    for directory in (inventory, scratch):
        run(temp, env, "git", "init", "--quiet", str(directory))
    elsewhere.mkdir()
    rules: dict[str, dict[str, str]] = {}
    plugins: dict[str, list[str]] = {}
    for host in (codex, claude):
        host.trust_projects(env, source, project, billing, inventory, scratch)
        if host is claude:
            host.trust_projects(env, old)
        for checkout in (project, billing):
            run(checkout, env, "tj", "plugins", "update", "--host", host.name)
            host.authorize(checkout, env)
            run(checkout, env, "tj", "plugins", "check", "--host", host.name)
        rules[host.name] = json.loads(publisher_reference(project, env, host.name))
        plugins[host.name] = json.loads(
            publisher_reference(project, env, host.name, "--selected")
        )
    known = {str(row["id"]) for row in listing(elsewhere, env, "--all")}

    # Before shutdown: TJ-managed Codex, then native Codex and Claude sessions.
    started: list[pexpect.spawn[str]] = []
    managed = open_terminal("tj", ["codex"], project, env)
    started.append(managed)
    ask(managed, codex, server, "Orders: the parser drops trailing zeros.")
    native_codex = open_terminal("codex", [], inventory, env)
    started.append(native_codex)
    ask(native_codex, codex, server, "Inventory: reconcile the warehouse counts.")
    native_claude = open_terminal("claude", [], billing, env)
    started.append(native_claude)
    ask(
        native_claude,
        claude,
        server,
        "Billing ledger: the invoice totals are off by one.",
    )
    for host in (codex, claude):
        stale = open_terminal(host.name, [], old, env)
        started.append(stale)
        ask(stale, host, server, f"Release notes: the {host.name} summary is late.")
    doomed = open_terminal("claude", [], scratch, env)
    started.append(doomed)
    ask(doomed, claude, server, "Scratch: a throwaway experiment.")
    shutdown(started, env)
    print("stopped every TJ, Codex and Claude process")

    everything = listing(elsewhere, env, "--all")
    sessions = {
        "managed codex": Session(
            codex,
            new_id([r for r in everything if r["cwd"] == str(project)], known, "codex"),
            project,
            True,
        ),
        "native codex": Session(
            codex,
            new_id(
                [r for r in everything if r["cwd"] == str(inventory)], known, "codex"
            ),
            inventory,
            False,
        ),
        "native claude": Session(
            claude,
            new_id(
                [r for r in everything if r["cwd"] == str(billing)], known, "claude"
            ),
            billing,
            True,
        ),
    }
    for host in (codex, claude):
        recorded = [row for row in everything if row["cwd"] == str(old)]
        sessions[f"old {host.name}"] = Session(
            host, new_id(recorded, known, host.name), old, True
        )
    gone = Session(
        claude,
        new_id([r for r in everything if r["cwd"] == str(scratch)], known, "claude"),
        scratch,
        False,
    )
    for name, session in sessions.items():
        print(f"found {name} {session.id} in {session.directory} from {elsewhere}")
    found = listing(elsewhere, env, "--all", "billing ledger")
    if [row["id"] for row in found] != [sessions["native claude"].id]:
        raise AssertionError(f"phrase search returned {found}")
    scoped = {str(row["id"]) for row in listing(project, env)}
    expected = {sessions["managed codex"].id, sessions["native claude"].id}
    if not expected <= scoped or sessions["native codex"].id in scoped:
        raise AssertionError(f"project-scoped listing returned {scoped}")
    print("phrase search and project scope select the right sessions")

    # A deleted worktree is reported and nothing starts.
    shutil.rmtree(scratch)
    server.requests.clear()
    missing = tj(elsewhere, env, "recover", "--resume", gone.id)
    if (
        not missing.returncode
        or "Recorded directory is missing" not in missing.stderr
        or server.requests
    ):
        raise AssertionError(
            f"missing worktree resume: {missing.returncode} {missing.stderr}"
        )
    print(f"missing worktree refused: {missing.stderr.strip()}")

    # Submit before the local MCP server has had any extra time to connect.
    early = sessions["native claude"]
    tab = open_terminal("tj", ["recover", "--resume", early.id], elsewhere, env)
    try:
        packet = ask(tab, early.host, server, "Immediate managed turn.", immediate=True)
        if occurrences(packet, IDENTITY[Client.CLAUDE]) != 1:
            raise AssertionError(
                "first recovered Claude turn must carry TJ guidance once"
            )
    finally:
        leave(tab)

    for name, session in sessions.items():
        terminal = open_terminal(
            "tj", ["recover", "--resume", session.id], elsewhere, env
        )
        packet = ask(terminal, session.host, server, f"Resumed {name}.")
        check_resumed(session, packet, rules[session.host.name], env, elsewhere, logs)
        if session.directory == old:
            # A publisher needs no startup hook; its skills carry the plugin's name.
            absent = [
                identity
                for identity in plugins[session.host.name]
                if not occurrences(packet, identity.partition("@")[0] + ":")
            ]
            if absent or not plugins[session.host.name]:
                raise AssertionError(f"{name} resumed without {absent or 'plugins'}")
            print(f"{name}: all {len(plugins[session.host.name])} plugins' skills sent")
        duplicate = tj(elsewhere, env, "recover", "--resume", session.id)
        if not duplicate.returncode or "already open" not in duplicate.stderr:
            raise AssertionError(f"duplicate resume of {name}: {duplicate.stderr}")
        print(f"duplicate resume of {name} refused: {duplicate.stderr.strip()}")
        leave(terminal)

    # Two resumes at once: exactly one opens the session.
    target = sessions["native codex"]
    racers = [
        open_terminal("tj", ["recover", "--resume", target.id], elsewhere, env)
        for _ in range(2)
    ]
    outcomes = [
        r.expect([re.escape(target.host.prompt_marker), pexpect.EOF], timeout=90)
        for r in racers
    ]
    if sorted(outcomes) != [0, 1]:
        raise AssertionError(
            f"concurrent resumes ended {outcomes}: {[r.before for r in racers]}"
        )
    loser = racers[outcomes.index(1)]
    if "already open" not in (loser.before or ""):
        raise AssertionError(
            f"the second concurrent resume did not report the owner: {loser.before}"
        )
    print("concurrent resumes: one terminal opened, the other was refused")
    for racer in racers:
        leave(racer)

    # Both closing a managed tab and exiting it normally release the native writer.
    managed_session = sessions["managed codex"]
    with in_kitty(env, temp / "kitty") as kitty:
        tab = open_terminal(
            "tj", ["recover", "--resume", managed_session.id], elsewhere, kitty
        )
        ask(tab, codex, server, "Orders: before closing the tab.")
        hang_up(tab)
    closed = ending(elsewhere, env, f"codex:{managed_session.id}")
    if closed != "tab-closed":
        raise AssertionError(f"closing the tab recorded {closed}")
    print("closing the tab recorded tab-closed")
    again = open_terminal(
        "tj", ["recover", "--resume", managed_session.id], elsewhere, env
    )
    packet = ask(again, codex, server, "Orders: after closing the managed tab.")
    check_resumed(managed_session, packet, rules[codex.name], env, elsewhere, logs)
    # A plain TUI can paint an input prompt before it discovers another owner.
    rival = open_terminal("codex", ["resume", "--last"], managed_session.directory, env)
    try:
        rival.expect_exact("This conversation is open in another app", timeout=60)
    finally:
        rival.send("q")
        leave(rival)
    leave(again)
    again.close()
    if again.exitstatus != 0:
        raise AssertionError("managed Codex did not exit normally")
    after_exit = open_terminal(
        "tj", ["recover", "--resume", managed_session.id], elsewhere, env
    )
    packet = ask(after_exit, codex, server, "Orders: after ordinary managed exit.")
    check_resumed(managed_session, packet, rules[codex.name], env, elsewhere, logs)
    leave(after_exit)
    print("managed exit released the native writer; the original UUID reopened")

    # The picker resolves --last internally, leaving no thread ID on its command line.
    for selector in (managed_session.id, "--last"):
        beside = open_terminal(
            "codex", ["resume", selector], managed_session.directory, env
        )
        ask(beside, codex, server, f"Plain Codex holding the session via {selector}.")
        joined = tj(elsewhere, env, "recover", "--resume", managed_session.id)
        expected = (
            "already open in process"
            if selector == managed_session.id
            else "Codex already has session"
        )
        if not joined.returncode or expected not in joined.stderr:
            raise AssertionError(f"resume beside codex resume {selector}: {joined}")
        leave(beside)

    # Plain Codex can leave the writer in this disposable profile's shared daemon.
    retained = tj(elsewhere, env, "recover", "--resume", managed_session.id)
    if not retained.returncode or "Codex already has session" not in retained.stderr:
        raise AssertionError(
            f"expected the native daemon to retain its writer: {retained}"
        )
    stopped = run(elsewhere, env, "codex", "app-server", "daemon", "stop")
    if json.loads(stopped.stdout).get("status") != "stopped":
        raise AssertionError(
            f"native daemon did not confirm stopping: {stopped.stdout}"
        )
    again = open_terminal(
        "tj", ["recover", "--resume", managed_session.id], elsewhere, env
    )
    packet = ask(again, codex, server, "Orders: after the native writer was released.")
    check_resumed(managed_session, packet, rules[codex.name], env, elsewhere, logs)
    leave(again)
    print("held native writers refused; released thread recovered with its original ID")

    # A native Codex session still held by Codex after an ordinary exit is refused.
    before = {str(row["id"]) for row in listing(elsewhere, env, "--all")}
    idle = open_terminal("tj", ["codex"], inventory, env)
    idle.expect_exact(codex.prompt_marker, timeout=90)
    loaded = open_terminal("codex", [], inventory, env)
    ask(loaded, codex, server, "Inventory: a session Codex keeps loaded.")
    leave(loaded)
    held = new_id(listing(elsewhere, env, "--all"), before, "codex")
    leave(idle)
    native = tj(elsewhere, env, "sessions", "show", f"codex:{held}")
    if not native.returncode or "is not registered" not in native.stderr:
        raise AssertionError(f"idle TJ terminal claimed a plain Codex thread: {native}")
    refusal = tj(elsewhere, env, "recover", "--resume", held)
    if not refusal.returncode or "Codex already has session" not in refusal.stderr:
        raise AssertionError(f"resume of a session Codex still holds: {refusal.stderr}")
    print(
        f"native Codex session still loaded by Codex refused: {refusal.stderr.strip()}"
    )

    fresh = open_terminal("tj", ["codex"], inventory, env)
    ask(fresh, codex, server, "Inventory: this terminal owns its new session.")
    leave(fresh)
    owned = new_id(listing(elsewhere, env, "--all"), before | {held}, "codex")
    owned_ending = ending(elsewhere, env, f"codex:{owned}")
    if owned_ending != "quit":
        raise AssertionError(f"TJ's own Codex thread ended {owned_ending}, not quit")
    print("fresh TJ Codex terminals bound only their own native threads")

    # Claude open natively outside TJ: TJ refuses instead of forking the transcript.
    claude_session = sessions["native claude"]
    outside = open_terminal(
        "claude", ["--resume", claude_session.id], claude_session.directory, env
    )
    outside.expect_exact(claude.prompt_marker, timeout=90)
    refused = tj(elsewhere, env, "recover", "--resume", claude_session.id)
    if not refused.returncode or "already open in process" not in refused.stderr:
        raise AssertionError(f"resume beside a native Claude: {refused.stderr}")
    print(f"native Claude open outside TJ refused: {refused.stderr.strip()}")
    leave(outside)

    # Neither host trusts its directory any more: each host's own prompt decides.
    # A host that just exited can still rewrite its profile, so revoke after it settles.
    time.sleep(5)
    profile = Path(env["CLAUDE_CONFIG_DIR"]) / ".claude.json"
    settings = json.loads(profile.read_text(encoding="utf-8"))
    settings["projects"][str(billing)]["hasTrustDialogAccepted"] = False
    profile.write_text(json.dumps(settings), encoding="utf-8")
    config = Path(env["CODEX_HOME"]) / "config.toml"
    entry = f'\n[projects.{json.dumps(str(inventory))}]\ntrust_level = "trusted"\n'
    if entry not in config.read_text(encoding="utf-8"):
        raise AssertionError("the Codex fixture's trust record changed shape")
    config.write_text(
        config.read_text(encoding="utf-8").replace(entry, ""), encoding="utf-8"
    )
    time.sleep(2)
    revoked = json.loads(profile.read_text(encoding="utf-8"))["projects"][str(billing)]
    if revoked.get("hasTrustDialogAccepted") is not False:
        raise AssertionError(f"Claude restored trust for {billing} by itself")
    print("revoked Claude trust for billing and Codex trust for inventory")

    for name in ("native claude", "native codex"):
        session = sessions[name]
        record = (
            profile
            if session.host is claude
            else Path(env["CODEX_HOME"]) / "config.toml"
        )
        terminal = open_terminal(
            "tj", ["recover", "--resume", session.id], elsewhere, env
        )
        asked = await_prompt_or_trust(terminal, session.host, record)
        ask(terminal, session.host, server, f"Trusted {name} again.", ready=True)
        leave(terminal)
        time.sleep(3)
        if asked:
            print(f"{name}: the native host asked for trust; TJ had not written it")
            continue
        if session.host is codex:
            # Codex 0.172's own `codex resume` re-trusts a directory the thread ran in;
            # TJ's writer check leaves the record alone (see the PR's trust evidence).
            again = entry in config.read_text(encoding="utf-8")
            print(f"{name}: Codex did not ask; it re-trusted the directory: {again}")
            continue
        projects = json.loads(profile.read_text(encoding="utf-8"))["projects"]
        if projects[str(billing)].get("hasTrustDialogAccepted") is not False:
            raise AssertionError(f"{name}: trust was granted without the host asking")
        print(f"{name}: the host did not ask and its trust record stayed revoked")


def main() -> None:
    root = Path(__file__).resolve().parents[1]
    refuse_tracking_tj(os.environ["PATH"])
    with (
        tempfile.TemporaryDirectory(prefix="tj-recovery-") as directory,
        Capture() as server,
    ):
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            logs = os.environ.get("TJ_RECOVERY_LOGS")
            verify(
                root,
                Path(directory),
                server,
                os.environ["PATH"],
                Path(logs) if logs else None,
            )
        finally:
            stop_codex_daemon(Path(directory) / "user" / ".codex")
            server.shutdown()
            worker.join()


if __name__ == "__main__":
    main()
