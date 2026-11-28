# /// script
# requires-python = ">=3.14"
# dependencies = ["pexpect==4.9.0"]
# ///
"""Verify standards delivery in a linked checkout with disposable native profiles."""

import gzip
import json
import os
import shutil
import subprocess
import tempfile
import threading
from functools import partial
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from uuid import uuid4

from compression import zstd
from native_hosts.claude.fixture import wait_for_tj_tools
from native_hosts.process import run
from native_hosts.registry import Client, Fixture
from native_project_switches import verify_project_switches
from native_terminal import BeforeSubmit, expect_refusal, submit

PROMPT = "Verify the project's startup standards."


def installed_python(env: dict[str, str]) -> str:
    launcher = shutil.which("tj", path=env["PATH"])
    if not launcher:
        raise RuntimeError("Install the candidate wheel in the fixture environment")
    return str(Path(launcher).resolve().with_name("python"))


def publisher_reference(
    project: Path, env: dict[str, str], host: str, *args: str
) -> str:
    """Read project selection or capture its publishers' startup text."""
    reference = Path(__file__).with_name("capture_publisher_context.py")
    return run(project, env, installed_python(env), str(reference), host, *args).stdout


def occurrences(value: object, text: str) -> int:
    if isinstance(value, str):
        return value.count(text)
    if isinstance(value, list):
        return sum(occurrences(item, text) for item in value)
    if isinstance(value, dict):
        return sum(occurrences(item, text) for item in value.values())
    return 0


def is_user_request(packet: object, field: str, prompt: str) -> bool:
    if not isinstance(packet, dict):
        return False
    # Titles can quote the prompt. Only a complete user text block starts the test turn.
    for message in packet.get(field, []):
        if not isinstance(message, dict) or message.get("role") != "user":
            continue
        content = message.get("content", [])
        if content == prompt or any(
            isinstance(part, dict) and part.get("text") == prompt for part in content
        ):
            return True
    return False


class Capture(ThreadingHTTPServer):
    """Capture only model requests and stop each CLI before it can take any action."""

    def __init__(self) -> None:
        self.requests: list[object] = []
        self.prompt = ""
        self.field = ""
        self.first: object = None
        self.received = threading.Event()
        super().__init__(("127.0.0.1", 0), Handler)


class Handler(BaseHTTPRequestHandler):
    server: Capture

    def do_POST(self) -> None:
        body = self.rfile.read(int(self.headers.get("Content-Length", "0")))
        match self.headers.get("Content-Encoding"):
            case "gzip":
                body = gzip.decompress(body)
            case "zstd":
                body = zstd.decompress(body)
            case _:
                pass
        if self.path.partition("?")[0].endswith(("/messages", "/responses")):
            packet = json.loads(body)
            self.server.requests.append(packet)
            if self.server.first is None and is_user_request(
                packet, self.server.field, self.server.prompt
            ):
                self.server.first = packet
                self.server.received.set()
        self.send_response(400)
        self.end_headers()
        self.wfile.write(b'{"error":{"message":"end of local test"}}')


def check_request(
    host: Fixture,
    project: Path,
    env: dict[str, str],
    server: Capture,
    rules: dict[str, str],
    expected: int,
    excluded: dict[str, str] | None = None,
    *,
    command: tuple[str, ...] | None = None,
    before_submit: BeforeSubmit | None = None,
) -> None:
    server.requests.clear()
    server.field = host.messages_field
    server.prompt = f"{PROMPT} {uuid4().hex}"
    server.first = None
    server.received.clear()
    submit(
        host,
        project,
        env,
        server.prompt,
        server.received,
        command=command,
        before_submit=before_submit,
    )
    counts = {name: occurrences(server.first, rule) for name, rule in rules.items()}
    if any(count != expected for count in counts.values()):
        raise AssertionError(
            f"{project.name} {host.name}: expected {expected} copies, got {counts}"
        )
    for name, rule in (excluded or {}).items():
        if occurrences(server.first, rule):
            raise AssertionError(
                f"{project.name} {host.name}: unexpected rule from {name}"
            )
    print(
        f"{host.name} in {project.name}: {len(rules)} rules, {expected} copies each, "
        f"{len(excluded or {})} other rules absent"
    )


def declares_handoff(packet: object) -> bool:
    return isinstance(packet, dict) and any(
        tool.get("name") == "mcp__tj_watch__handoff" for tool in packet.get("tools", [])
    )


def check_claude_routing(
    host: Fixture, project: Path, env: dict[str, str], server: Capture
) -> None:
    policy = run(
        project,
        env,
        installed_python(env),
        "-c",
        "from tjentic.sessions.launch import ROUTING_POLICY; print(ROUTING_POLICY)",
    ).stdout.strip()
    expected = {"TJ routing policy": policy}
    check_request(host, project, env, server, expected, 1)
    # Start outside TJ, then submit the very first managed turn to the same UUID.
    identity = str(uuid4())
    check_request(
        host,
        project,
        env,
        server,
        expected,
        0,
        command=("claude", "--session-id", identity),
    )
    if declares_handoff(server.first):
        raise AssertionError("native Claude control unexpectedly exposes TJ handoff")
    check_request(
        host,
        project,
        env,
        server,
        expected,
        1,
        command=("tj", "claude", "--resume", identity),
    )
    # The native /mcp screen reports its connected server before we submit a prompt.
    check_request(
        host, project, env, server, expected, 1, before_submit=wait_for_tj_tools
    )
    if not declares_handoff(server.first):
        raise AssertionError("connected Claude did not declare TJ handoff to its model")


def check_blocked(
    host: Fixture,
    project: Path,
    env: dict[str, str],
    server: Capture,
    result: subprocess.CompletedProcess[str],
) -> None:
    if not result.returncode or not result.stderr.strip():
        raise AssertionError(f"{host.name} accepted the incomplete installation")
    server.requests.clear()
    expect_refusal(host, project, env, result.stderr)
    if server.requests:
        raise AssertionError(
            f"tj {host.name} contacted the model during a blocked launch"
        )


def verify(root: Path, temp: Path, server: Capture, search_path: str) -> None:
    source, project, control = temp / "primary", temp / "linked", temp / "control"
    home = temp / "user"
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
    hosts = [client.fixture() for client in Client]
    for host in hosts:
        host.configure(home, url, env)
    # Copy the committed candidate into a real registered sibling worktree.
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
    run(temp, env, "git", "init", "--quiet", str(control))
    instructions = (project / "AGENTS.md").read_text(encoding="utf-8")
    _, title, remainder = instructions.partition("## Migrating from TJ Agents\n")
    rationale = remainder.partition("\n## ")[0].strip()
    if not title or not rationale:
        raise AssertionError(
            "Missing portable TJ Agents migration guidance in AGENTS.md"
        )
    project_rules = {"AGENTS.md": rationale}
    for host in hosts:
        host.trust_projects(env, source, project, control)
        selected = json.loads(
            publisher_reference(project, env, host.name, "--selected")
        )
        if not selected:
            check_request(host, project, env, server, {"AGENTS.md": rationale}, 1)
            check_request(host, control, env, server, {"AGENTS.md": rationale}, 0)
            continue
        command = ("tj", "plugins", "check", "--host", host.name)
        status = run(project, env, *command, check=False)
        check_blocked(host, project, env, server, status)
        run(project, env, "tj", "plugins", "update", "--host", host.name)
        authorized = host.authorize(
            project, env, partial(check_blocked, host, project, env, server)
        )
        run(project, env, *command)
        rules = json.loads(publisher_reference(project, env, host.name))
        if rules and not authorized:
            raise AssertionError(f"{host.name} accepted unreviewed startup hooks")
        rules["AGENTS.md"] = rationale
        project_rules.update(rules)
        profile_record = host.profile_record(env)
        before = profile_record.read_bytes()
        run(project, env, "tj", "plugins", "update", "--host", host.name)
        if profile_record.read_bytes() != before:
            raise AssertionError(
                f"{host.name} changed its configuration on repeated update"
            )
        check_request(host, project, env, server, rules, 1)
        check_request(host, control, env, server, rules, 0)
    check_claude_routing(Client.CLAUDE.fixture(), control, env, server)
    verify_project_switches(
        temp,
        env,
        server,
        control,
        project_rules,
        hosts,
        check_request,
        check_blocked=check_blocked,
    )


def main() -> None:
    root = Path(__file__).resolve().parents[1]
    with (
        tempfile.TemporaryDirectory(prefix="tj-startup-") as directory,
        Capture() as server,
    ):
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            verify(root, Path(directory), server, os.environ["PATH"])
        finally:
            server.shutdown()
            worker.join()


if __name__ == "__main__":
    main()
