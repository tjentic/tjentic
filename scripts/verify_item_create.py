# /// script
# requires-python = ">=3.14"
# dependencies = ["pexpect==4.9.0"]
# ///
"""Exercise the installed item CLI and native MCP clients against local trackers."""

import json
import os
import subprocess
import tempfile
from collections import Counter
from collections.abc import Iterator
from pathlib import Path
from uuid import uuid4

from native_hosts.installation import refuse_tracking_tj
from native_hosts.item_trackers import PAT, Boards
from native_hosts.process import run, write
from native_hosts.registry import Client, Fixture
from native_hosts.tool_model import Model, serving
from verify_native_recovery import leave, spawn, stop_codex_daemon


def record(value: object) -> dict[str, object]:
    """Read the listener's JSON record inside a real CLI or MCP response."""
    for entry in records(value):
        if "ref" in entry and "state" in entry:
            return entry
    raise AssertionError(f"missing tracker record in {value!r}")


def records(value: object) -> Iterator[dict[str, object]]:
    if isinstance(value, str):
        try:
            value = json.loads(value)
        except ValueError:
            return
    if isinstance(value, dict):
        yield value
        value = list(value.values())
    if isinstance(value, list):
        for child in value:
            yield from records(child)


def check(item: dict[str, object], expected: str, reference: str, request: str) -> None:
    assert item["outcome"] == expected, item
    assert item["state"] == "complete" and item["request"] == request, item
    assert item["ref"] == reference, item
    if expected == "created":
        assert item["url"], item


def plain(
    project: Path, empty: Path, env: dict[str, str], fixture: Path, boards: Boards
) -> None:
    refused = run(
        empty, env, "tj", "item", "create", "--title", "No tracker", check=False
    )
    assert refused.returncode and "selects no tracker" in refused.stderr, refused
    assert not (fixture / "calls").exists() and boards.requests == 0

    request = str(uuid4())
    args = [
        "tj",
        "item",
        "create",
        "--tracker",
        "issues",
        "--request-id",
        request,
        "--title",
        "Lost reply",
    ]
    write(fixture / "once-create", "lose")
    issue = "github:github.com/paper/widget:1"
    for _ in range(2):
        interrupted = run(project, env, *args, check=False)
        assert (
            interrupted.returncode
            and request in interrupted.stderr
            and issue in interrupted.stderr
        ), interrupted
    resolved = record(
        run(project, env, "tj", "item", "resolve", request, "--created", issue).stdout
    )
    assert resolved["ref"] == issue and resolved["state"] == "complete", resolved
    check(record(run(project, env, *args).stdout), "recorded", issue, request)

    request = str(uuid4())
    args = [
        "tj",
        "item",
        "create",
        "--tracker",
        "boards",
        "--request-id",
        request,
        "--title",
        "Plain Azure",
    ]
    # The project names a server the user has not approved yet.
    unapproved = run(project, env, *args, check=False)
    assert unapproved.returncode, unapproved
    assert f'tj item allow "{boards.collection}"' in unapproved.stderr, unapproved
    assert boards.requests == 0
    run(project, env, "tj", "item", "allow", boards.collection)
    for expected in ("created", "recorded"):
        check(
            record(run(project, env, *args).stdout),
            expected,
            f"azure-devops:{boards.collection}:1",
            request,
        )
    print(
        "Plain tj item resolved a lost GitHub reply, refused an unapproved Azure "
        "server and created one Azure item once it was approved",
        flush=True,
    )


def managed(
    host: Fixture,
    project: Path,
    env: dict[str, str],
    model: Model,
    boards: Boards,
    index: int,
    *,
    selected: bool,
) -> None:
    terminal = spawn("tj", [host.name], project, env, None)
    try:
        terminal.expect_exact(host.prompt_marker, timeout=90)
        if not selected:
            result = model.invoke(
                terminal, host, "create_item", {"title": "No tracker"}
            )
            assert "selects no tracker" in json.dumps(result), result
            return
        references = {
            "issues": f"github:github.com/paper/widget:{index}",
            "boards": f"azure-devops:{boards.collection}:{index}",
        }
        for tracker, reference in references.items():
            title = f"{host.name} managed {tracker}"
            request = str(uuid4())
            arguments = {"tracker": tracker, "title": title, "request_id": request}
            for expected in ("created", "recorded"):
                item = record(model.invoke(terminal, host, "create_item", arguments))
                check(item, expected, reference, request)
                print(f"{host.name} {expected} {reference}", flush=True)
    finally:
        leave(terminal)


def verify(temp: Path, search_path: str, model: Model, boards: Boards) -> None:
    home, fixture = temp / "user", temp / "bin"
    # Claude's auto-mode classifier is a second model. Approve only the fixture tool
    # in its disposable profile so the check can run entirely on loopback.
    write(
        home / ".claude" / "settings.json",
        json.dumps(
            {
                "permissions": {
                    "allow": ["mcp__tj_watch__create_item"],
                }
            }
        ),
    )
    fixture.mkdir()
    source = Path(__file__).resolve().parents[1] / "tj"
    subprocess.run(
        ["rustc", "--edition=2024", "tests/it/fixtures/gh.rs", "-o", fixture / "gh"],
        cwd=source,
        check=True,
    )
    # Codex forwards PATH to its MCP server, so both hosts run the same gh fixture.
    env = {
        "HOME": str(home),
        "XDG_STATE_HOME": str(home / "state"),
        "XDG_CONFIG_HOME": str(home / ".config"),
        "PATH": os.pathsep.join((str(fixture), search_path)),
        "TMPDIR": str(temp),
        "LANG": "C.UTF-8",
        "TERM": "xterm-256color",
        "GIT_TERMINAL_PROMPT": "0",
        "GIT_CONFIG_NOSYSTEM": "1",
        "GH_TOKEN": PAT,
        "AZURE_DEVOPS_EXT_PAT": PAT,
    }
    # Fail locally if the tool dropped the explicitly supplied Azure credential.
    write(fixture / "az", "#!/bin/sh\nexit 1\n")
    (fixture / "az").chmod(0o755)
    project, empty = temp / "project", temp / "empty"
    for checkout in (project, empty):
        run(temp, env, "git", "init", "-q", str(checkout))
    write(
        project / ".tjentic/tracker.toml",
        '[trackers.issues]\nprovider="github"\nrepository="paper/widget"\ncreate="allow"\n'
        '[trackers.boards]\nprovider="azure-devops"\norganization="contoso"\nproject="Web"\n'
        f'work_item_type="Task"\ncreate="allow"\nurl={json.dumps(boards.collection)}\n',
    )
    plain(project, empty, env, fixture, boards)
    try:
        for index, client in enumerate(Client, start=2):
            host = client.fixture()
            host.configure(home, f"http://127.0.0.1:{model.server_port}", env)
            host.trust_projects(env, project, empty)
            managed(host, project, env, model, boards, index, selected=True)
            before = (fixture / "calls").read_bytes(), boards.requests
            managed(host, empty, env, model, boards, index, selected=False)
            assert before == ((fixture / "calls").read_bytes(), boards.requests)
    finally:
        stop_codex_daemon(home / ".codex")

    github_titles = [
        json.loads(file.read_text(encoding="utf-8"))["title"]
        for file in (fixture / "issues").glob("*.json")
    ]
    assert Counter(github_titles) == Counter(
        ["Lost reply", *(f"{host.value} managed issues" for host in Client)]
    )
    assert Counter(boards.titles) == Counter(
        ["Plain Azure", *(f"{host.value} managed boards" for host in Client)]
    )
    calls = (fixture / "calls").read_text(encoding="utf-8").splitlines()
    assert sum(
        call.startswith("POST repos/paper/widget/issues ") for call in calls
    ) == len(github_titles)
    assert boards.requests == len(boards.titles)
    print("Each tracker received three creates across CLI and native sessions.")


def main() -> None:
    model, boards = Model(), Boards()
    refuse_tracking_tj(os.environ["PATH"])
    with (
        tempfile.TemporaryDirectory(prefix="tj-items-") as temp,
        serving(model),
        serving(boards),
    ):
        verify(Path(temp), os.environ["PATH"], model, boards)


if __name__ == "__main__":
    main()
