# /// script
# requires-python = ">=3.14"
# dependencies = ["pexpect==4.9.0"]
# ///
"""Prove the installed tj creates each tracker item exactly once.

One loopback server stands in for the model behind Claude Code and Codex, for GitHub's
REST API behind a `gh` stand-in, and for an Azure DevOps organization. It keeps every
issue and work item in memory, so each check counts what the trackers really hold.

From a plain terminal, `tj item create` refuses a project that selects no tracker before
anything is written, creates a GitHub issue or an Azure Boards work item once, and keeps
it once through a denied write, a lost reply and a concurrent retry. Inside `tj claude`
and `tj codex`, the scripted model calls TJ's injected `create_item` tool: the first
host creates the item, the other host's identical request returns the recorded one,
and a project without a selection gets an error result without any tracker request.
Codex reaches Azure only through the `AZURE_DEVOPS_EXT_PAT` and `TJ_AZURE_DEVOPS_URL`
it forwards to TJ's tool server. The stand-in's address comes from that user-level
variable, because a repository's tracker selection may not redirect the credential.
"""

import base64
import contextlib
import gzip
import json
import os
import re
import signal
import subprocess
import sys
import tempfile
import threading
import time
from collections.abc import Iterator
from dataclasses import dataclass, field
from datetime import UTC, datetime
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, unquote, urlsplit
from uuid import uuid4

import pexpect
from compression import zstd
from native_hosts.process import run, write
from native_hosts.registry import Client, Fixture
from verify_native_recovery import stop_codex_daemon
from verify_native_startup import is_user_request

REPOSITORY = "paper/widget"
ORGANIZATION, PROJECT, WORK_ITEM_TYPE = "contoso", "Widget Board", "Task"
FIELD = ("attribution", "Custom.Attribution", "TechOps")
TOOL = "create_item"
# One word: TUIs place each word with cursor moves, so spaces never reach the PTY.
FINAL = "TrackerItemHandled"
# Claude names MCP tools mcp__<server>__<tool>; the request's tool list confirms it.
CLAUDE_TOOL = f"mcp__tj_watch__{TOOL}"
# Claude asks "Do you want to proceed?"; Codex offers "Always allow" among its choices.
APPROVAL = re.compile(r"Always allow|Do you want to proceed")

GH = '''#!{python} -I
"""A `gh api -i` stand-in that forwards each call to the harness's fake GitHub."""
import json, sys, urllib.request

call = {{"args": sys.argv[1:], "input": None}}
if "--input" in call["args"]:
    call["input"] = sys.stdin.read()
opener = urllib.request.build_opener(urllib.request.ProxyHandler({{}}))
headers = {{"Content-Type": "application/json"}}
request = urllib.request.Request({url!r}, json.dumps(call).encode(), headers)
with opener.open(request, timeout=120) as reply:
    answer = json.load(reply)
sys.stdout.write(
    f"HTTP/2.0 {{answer['status']}} {{answer['reason']}}\\n"
    f"Content-Type: application/json\\n\\n{{answer['body']}}"
)
sys.exit(0 if answer["status"] < 400 else 1)
'''
AZ = "#!/bin/sh\necho 'az is not available in this fixture' >&2\nexit 1\n"


def stamp() -> str:
    return datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ")


@dataclass
class Tracker:
    """One fake tracker's items, requests and planned misbehaviour."""

    items: list[dict[str, object]] = field(default_factory=list)
    calls: list[tuple[str, str]] = field(default_factory=list)
    mode: str | None = None
    posting: threading.Event = field(default_factory=threading.Event)
    release: threading.Event = field(default_factory=threading.Event)

    def creates(self) -> int:
        return sum(
            1 for method, kind in self.calls if (method, kind) == ("POST", "create")
        )

    def plan(self) -> str | None:
        """Take the one-shot mode for this create: deny, lose or pause."""
        mode, self.mode = self.mode, None
        if mode == "pause":
            self.posting.set()
            if not self.release.wait(timeout=60):
                raise AssertionError("the paused create was never released")
        return mode


@dataclass
class Turn:
    """What the scripted model does for one prompt, and the tool result it got back."""

    prompt: str = ""
    messages: str = ""
    arguments: dict[str, object] = field(default_factory=dict)
    call_id: str = ""
    tool: str | None = None
    problem: str | None = None
    searched: tuple[str, str] | None = None
    approvals: int = 0
    asked: threading.Event = field(default_factory=threading.Event)
    answered: threading.Event = field(default_factory=threading.Event)
    result: object = None


class Server(ThreadingHTTPServer):
    """Model, GitHub and Azure DevOps fakes on one loopback port."""

    def __init__(self, pat: str) -> None:
        self.github = Tracker()
        self.azure = Tracker()
        self.pat = pat
        self.turn = Turn()
        self.lock = threading.Lock()
        self.requests: list[object] = []
        super().__init__(("127.0.0.1", 0), FakeHandler)

    @property
    def url(self) -> str:
        return f"http://127.0.0.1:{self.server_port}"

    def tracker_calls(self) -> int:
        return len(self.github.calls) + len(self.azure.calls)


class FakeHandler(BaseHTTPRequestHandler):
    server: Server

    def do_GET(self) -> None:
        self.route(b"")

    def do_PATCH(self) -> None:
        self.route(self.rfile.read(int(self.headers.get("Content-Length", "0"))))

    def do_POST(self) -> None:
        path = self.path.partition("?")[0]
        if path.endswith(("/messages", "/responses")):
            self.model()
            return
        self.route(self.rfile.read(int(self.headers.get("Content-Length", "0"))))

    def log_message(self, *args: object) -> None:
        pass

    def send(self, status: int, body: str, kind: str = "application/json") -> None:
        data = body.encode()
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def route(self, body: bytes) -> None:
        path = urlsplit(self.path).path
        if path == "/gh":
            status, reason, reply = github(self.server, json.loads(body))
            self.send(
                200, json.dumps({"status": status, "reason": reason, "body": reply})
            )
        elif path.startswith(f"/azure/{ORGANIZATION}/"):
            status, reply = azure(self.server, self, body)
            self.send(status, json.dumps(reply))
        else:
            self.send(404, '{"message":"Not Found"}')

    def model(self) -> None:
        """Answer a model request: the test turn's next step, or a refusal."""
        packet = json.loads(self.decoded())
        anthropic = self.path.partition("?")[0].endswith("/messages")
        with self.server.lock:
            self.server.requests.append(packet)
            events = script(self.server.turn, packet, anthropic)
        if events is None:
            self.send(400, '{"error":{"message":"end of local test"}}')
            return
        if not packet.get("stream", True):
            self.send(400, '{"error":{"message":"the test turn streams"}}')
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Connection", "close")
        self.end_headers()
        for name, data in events:
            self.wfile.write(f"event: {name}\ndata: {json.dumps(data)}\n\n".encode())
        self.wfile.flush()
        self.close_connection = True

    def decoded(self) -> bytes:
        body = self.rfile.read(int(self.headers.get("Content-Length", "0")))
        match self.headers.get("Content-Encoding"):
            case "gzip":
                return gzip.decompress(body)
            case "zstd":
                return zstd.decompress(body)
            case _:
                return body


# The scripted model.


def tool_names(packet: dict[str, object]) -> Iterator[tuple[str | None, str]]:
    """(namespace, name) of every tool offered, including namespaced groups."""
    for tool in packet.get("tools") or []:
        if not isinstance(tool, dict):
            continue
        if isinstance(tool.get("tools"), list):
            for inner in tool["tools"]:
                if isinstance(inner, dict) and isinstance(inner.get("name"), str):
                    yield tool.get("name"), inner["name"]
        elif isinstance(tool.get("name"), str):
            yield None, tool["name"]


def tool_output(packet: object, call_id: str) -> object:
    """The tool result item that answers `call_id`, wherever the host placed it."""
    if isinstance(packet, list):
        for item in packet:
            if (found := tool_output(item, call_id)) is not None:
                return found
    elif isinstance(packet, dict):
        kind = str(packet.get("type", ""))
        if call_id in (packet.get("tool_use_id"), packet.get("call_id")) and (
            kind == "tool_result" or kind.endswith("_output")
        ):
            return packet
        for value in packet.values():
            if (found := tool_output(value, call_id)) is not None:
                return found
    return None


def script(
    turn: Turn, packet: dict[str, object], anthropic: bool
) -> list[tuple[str, object]] | None:
    """The model's next step: call the item tool, load it first, or end the turn."""
    if turn.call_id and (output := tool_output(packet, turn.call_id)) is not None:
        turn.result = output
        turn.answered.set()
        return text_events(FINAL) if anthropic else response_text(FINAL)
    if turn.asked.is_set() or not is_user_request(packet, turn.messages, turn.prompt):
        return None
    offered = [
        (space, name) for space, name in tool_names(packet) if name.endswith(TOOL)
    ]
    if not offered and not turn.searched and (search := deferred(packet)):
        # Claude defers MCP tools behind its tool search; load the item tool first.
        turn.searched = search
        query = json.dumps({"query": f"select:{search[1]}"})
        return tool_events(search[0], f"toolu_{uuid4().hex[:24]}", query)
    turn.asked.set()
    if len(offered) != 1:
        turn.problem = f"expected one {TOOL} tool, the host offered {offered}"
        return None
    namespace, name = offered[0]
    turn.tool = f"{name} in namespace {namespace}" if namespace else name
    arguments = json.dumps(turn.arguments)
    if anthropic:
        return tool_events(name, turn.call_id, arguments)
    return response_call(namespace, name, turn.call_id, arguments)


def strings(value: object) -> Iterator[str]:
    if isinstance(value, str):
        yield value
    elif isinstance(value, dict):
        yield from strings(list(value.values()))
    elif isinstance(value, list):
        for item in value:
            yield from strings(item)


def deferred(packet: dict[str, object]) -> tuple[str, str] | None:
    """The tool search and the item tool's name, when the host lists it as deferred."""
    searches = [name for _, name in tool_names(packet) if name == "ToolSearch"]
    text = "\n".join(strings([packet.get("system"), packet.get("messages")]))
    names = set(re.findall(rf"\b\w*{TOOL}\b", text))
    if len(searches) != 1 or len(names) != 1:
        return None
    return searches[0], names.pop()


def message_events(
    block: dict[str, object], delta: dict[str, object], stop: str
) -> list:
    message = {
        "id": f"msg_{uuid4().hex}",
        "type": "message",
        "role": "assistant",
        "model": "claude-fixture",
        "content": [],
        "stop_reason": None,
        "stop_sequence": None,
        "usage": {"input_tokens": 1, "output_tokens": 1},
    }
    return [
        ("message_start", {"type": "message_start", "message": message}),
        (
            "content_block_start",
            {"type": "content_block_start", "index": 0, "content_block": block},
        ),
        (
            "content_block_delta",
            {"type": "content_block_delta", "index": 0, "delta": delta},
        ),
        ("content_block_stop", {"type": "content_block_stop", "index": 0}),
        (
            "message_delta",
            {
                "type": "message_delta",
                "delta": {"stop_reason": stop, "stop_sequence": None},
                "usage": {"output_tokens": 1},
            },
        ),
        ("message_stop", {"type": "message_stop"}),
    ]


def tool_events(name: str, call_id: str, arguments: str) -> list:
    block = {"type": "tool_use", "id": call_id, "name": name, "input": {}}
    delta = {"type": "input_json_delta", "partial_json": arguments}
    return message_events(block, delta, "tool_use")


def text_events(text: str) -> list:
    block = {"type": "text", "text": ""}
    return message_events(block, {"type": "text_delta", "text": text}, "end_turn")


def response_events(item: dict[str, object]) -> list:
    identity = f"resp_{uuid4().hex}"
    usage = {
        "input_tokens": 1,
        "input_tokens_details": {"cached_tokens": 0},
        "output_tokens": 1,
        "output_tokens_details": {"reasoning_tokens": 0},
        "total_tokens": 2,
    }
    return [
        (
            "response.created",
            {"type": "response.created", "response": {"id": identity}},
        ),
        (
            "response.output_item.done",
            {"type": "response.output_item.done", "output_index": 0, "item": item},
        ),
        (
            "response.completed",
            {
                "type": "response.completed",
                "response": {"id": identity, "usage": usage},
            },
        ),
    ]


def response_call(
    namespace: str | None, name: str, call_id: str, arguments: str
) -> list:
    item = {
        "type": "function_call",
        "id": f"fc_{uuid4().hex}",
        "call_id": call_id,
        "name": name,
        "arguments": arguments,
    }
    if namespace:
        item["namespace"] = namespace
    return response_events(item)


def response_text(text: str) -> list:
    return response_events(
        {
            "type": "message",
            "role": "assistant",
            "id": f"msg_{uuid4().hex}",
            "content": [{"type": "output_text", "text": text}],
        }
    )


# The fake GitHub REST API, as `gh api -i` reports it.


def github(server: Server, call: dict[str, object]) -> tuple[int, str, str]:
    args = iter(call["args"])
    method, path, params, hostname, include = "GET", "", {}, None, False
    for word in args:
        match word:
            case "api":
                pass
            case "-i":
                include = True
            case "--hostname":
                hostname = next(args)
            case "--input":
                next(args)
            case "--method":
                method = next(args)
            case "-f":
                key, _, value = next(args).partition("=")
                params[key] = value
            case _:
                path = word
    if hostname != "github.com" or not include:
        raise AssertionError(f"unexpected gh invocation {call['args']}")
    tracker = server.github
    segments = path.split("/")
    with server.lock:
        kind = "create" if method == "POST" and len(segments) == 4 else method.lower()
        tracker.calls.append((method, kind))
    if segments[:3] != ["repos", *REPOSITORY.split("/")] or segments[3:4] != ["issues"]:
        return 404, "Not Found", '{"message":"Not Found"}'
    match method, segments[4:]:
        case "POST", []:
            mode = tracker.plan()
            if mode == "deny":
                return 403, "Forbidden", '{"message":"Resource not accessible"}'
            draft = json.loads(str(call["input"]))
            with server.lock:
                number = len(tracker.items) + 1
                issue = {
                    "number": number,
                    "id": 7000 + number,
                    "html_url": f"https://github.com/{REPOSITORY}/issues/{number}",
                    "title": draft["title"],
                    "body": draft.get("body") or None,
                    "created_at": stamp(),
                    "updated_at": stamp(),
                }
                tracker.items.append(issue)
            if mode == "lose":
                return 502, "Bad Gateway", '{"message":"Server Error"}'
            return 201, "Created", json.dumps(issue)
        case "GET", []:
            since = params.get("since", "")
            page, size = int(params.get("page", "1")), int(params.get("per_page", "30"))
            newest = sorted(tracker.items, key=lambda i: -int(i["number"]))
            found = [i for i in newest if str(i["updated_at"]) >= since]
            return 200, "OK", json.dumps(found[(page - 1) * size : page * size])
        case "GET", [number]:
            for issue in tracker.items:
                if str(issue["number"]) == number:
                    return 200, "OK", json.dumps(issue)
            return 404, "Not Found", '{"message":"Not Found"}'
        case "GET", [number, "sub_issues"]:
            subs = [{"id": i["id"]} for i in tracker.items if i.get("parent") == number]
            return 200, "OK", json.dumps(subs if params.get("page", "1") == "1" else [])
        case "POST", [number, "sub_issues"]:
            child = json.loads(str(call["input"]))["sub_issue_id"]
            for issue in tracker.items:
                if issue["id"] == child:
                    issue["parent"] = number
            return 201, "Created", json.dumps({"id": child})
    return 404, "Not Found", '{"message":"Not Found"}'


# The fake Azure DevOps REST API.


def work_json(server: Server, work: dict[str, object]) -> dict[str, object]:
    base = f"{server.url}/azure/{ORGANIZATION}"
    value: dict[str, object] = {
        "id": work["id"],
        "rev": work["rev"],
        "fields": {"System.Title": work["title"]},
        "_links": {
            "html": {"href": f"{base}/Widget%20Board/_workitems/edit/{work['id']}"}
        },
    }
    if work.get("parent"):
        value["relations"] = [
            {
                "rel": "System.LinkTypes.Hierarchy-Reverse",
                "url": f"{base}/_apis/wit/workItems/{work['parent']}",
            }
        ]
    return value


def literal(query: str, marker: str) -> str:
    """The WIQL string literal after `marker`, with doubled quotes undone."""
    text = query.partition(marker)[2]
    return re.match(r"((?:[^']|'')*)'", text).group(1).replace("''", "'")


def azure(server: Server, request: FakeHandler, body: bytes) -> tuple[int, object]:
    parts = urlsplit(request.path)
    segments = [unquote(s) for s in parts.path.split("/")[3:]]
    query = parse_qs(parts.query)
    tracker, method = server.azure, request.command
    kind = (
        "create"
        if method == "POST" and segments[-1].startswith("$")
        else method.lower()
    )
    with server.lock:
        tracker.calls.append((method, kind))
    expected = "Basic " + base64.b64encode(f":{server.pat}".encode()).decode()
    if request.headers.get("Authorization") != expected:
        return 401, {"message": "TF400813: the credential was not accepted"}
    if query.get("api-version") != ["7.1"]:
        return 400, {"message": "api-version 7.1 expected"}
    match method, segments:
        case "POST", [project, "_apis", "wit", "workitems", kind_name]:
            if project != PROJECT or kind_name != f"${WORK_ITEM_TYPE}":
                return 404, {"message": f"no work item type {kind_name} in {project}"}
            if request.headers.get("Content-Type") != "application/json-patch+json":
                return 415, {"message": "a JSON Patch document is expected"}
            ops = {op["path"]: op["value"] for op in json.loads(body)}
            mode = tracker.plan()
            if mode == "deny":
                return 401, {"message": "TF400813: not authorized"}
            with server.lock:
                work = {
                    "id": 4100 + len(tracker.items),
                    "rev": 1,
                    "title": ops["/fields/System.Title"],
                    "fields": ops,
                    "created": stamp(),
                }
                tracker.items.append(work)
            if mode == "lose":
                return 502, {"message": "Bad Gateway"}
            return 200, work_json(server, work)
        case "POST", [_, "_apis", "wit", "wiql"]:
            if query.get("timePrecision") != ["true"]:
                return 400, {"message": "timePrecision expected"}
            wiql = json.loads(body)["query"]
            title = literal(wiql, "[System.Title] = '")
            since = literal(wiql, "[System.CreatedDate] >= '")
            found = [
                {"id": w["id"]}
                for w in tracker.items
                if w["title"] == title and str(w["created"]) >= since
            ]
            return 200, {"workItems": found}
        case "GET", ["_apis", "wit", "workitems"]:
            ids = query.get("ids", [""])[0].split(",")
            value = [work_json(server, w) for w in tracker.items if str(w["id"]) in ids]
            return 200, {"count": len(value), "value": value}
        case "GET", ["_apis", "wit", "workitems", identity]:
            for work in tracker.items:
                if str(work["id"]) == identity:
                    return 200, work_json(server, work)
            return 404, {"message": "no such work item"}
        case "PATCH", ["_apis", "wit", "workitems", identity]:
            test, add = json.loads(body)
            for work in tracker.items:
                if str(work["id"]) == identity:
                    if test["value"] != work["rev"]:
                        return 412, {"message": "the work item changed"}
                    work["parent"] = add["value"]["url"].rsplit("/", 1)[1]
                    work["rev"] = int(work["rev"]) + 1
                    return 200, work_json(server, work)
            return 404, {"message": "no such work item"}
    return 404, {"message": "Not Found"}


# Checks.


@dataclass(frozen=True, slots=True)
class Projects:
    empty: Path
    github: Path
    azure: Path


def tj(cwd: Path, env: dict[str, str], *args: str) -> subprocess.CompletedProcess[str]:
    return run(cwd, env, "tj", *args, check=False)


def created(
    result: subprocess.CompletedProcess[str], outcome: str
) -> dict[str, object]:
    if result.returncode:
        raise AssertionError(f"tj item create failed: {result.stderr}")
    record = json.loads(result.stdout)
    if record["outcome"] != outcome:
        raise AssertionError(f"expected outcome {outcome}, got {record}")
    return record


def create_args(title: str, description: str, *extra: str) -> list[str]:
    return [
        "item",
        "create",
        f"--title={title}",
        f"--description={description}",
        *extra,
    ]


def counts(tracker: Tracker, items: int, creates: int, what: str) -> None:
    if (len(tracker.items), tracker.creates()) != (items, creates):
        raise AssertionError(
            f"{what}: expected {items} items from {creates} creates, the fake holds "
            f"{len(tracker.items)} from {tracker.creates()}"
        )


def github_ref(number: int) -> str:
    return f"github:github.com/{REPOSITORY}:{number}"


def latest(tracker: Tracker) -> str:
    """The scoped reference of the tracker's newest item."""
    item = tracker.items[-1]
    if "number" in item:
        return github_ref(int(item["number"]))
    return f"azure-devops:dev.azure.com/{ORGANIZATION}:{item['id']}"


def check_no_selection(projects: Projects, env: dict[str, str], server: Server) -> None:
    result = tj(projects.empty, env, *create_args("Nowhere to go", "No tracker."))
    if not result.returncode or "selects no tracker" not in result.stderr:
        raise AssertionError(f"no selection: {result.returncode} {result.stderr}")
    if server.tracker_calls():
        raise AssertionError("tj contacted a tracker for a project with no selection")
    state = Path(env["XDG_STATE_HOME"])
    if list(state.rglob("workflows.sqlite3")):
        raise AssertionError(f"tj created a workflow database under {state}")
    print(f"1. no selection refused before any write: {result.stderr.strip()}")


def check_github(projects: Projects, env: dict[str, str], server: Server) -> None:
    args = create_args("Parser drops trailing zeros", "Seen in 1.10 -> 1.1.")
    first = created(tj(projects.github, env, *args), "created")
    if (
        first["ref"] != github_ref(1)
        or first["url"] != server.github.items[0]["html_url"]
    ):
        raise AssertionError(f"unexpected GitHub item {first}")
    again = created(tj(projects.github, env, *args), "recorded")
    if again["ref"] != first["ref"]:
        raise AssertionError(f"the repeat returned {again['ref']}, not {first['ref']}")
    counts(server.github, 1, 1, "GitHub")
    print(
        f"2. plain terminal created {first['ref']} <{first['url']}>, then recorded it"
    )


def check_azure(projects: Projects, env: dict[str, str], server: Server) -> None:
    name, path, value = FIELD
    args = create_args("Reconcile warehouse counts", "Counts drift\nafter sync.")
    # A checked-in selection that would send the credential elsewhere is refused.
    selection = projects.azure / ".tjentic/tracker.toml"
    original = selection.read_text(encoding="utf-8")
    selection.write_text(
        original.replace(
            'create = "allow"', 'url = "https://collector.example/x"\ncreate = "allow"'
        ),
        encoding="utf-8",
    )
    redirected = tj(projects.azure, env, *args, f"--field={name}={value}")
    selection.write_text(original, encoding="utf-8")
    if (
        not redirected.returncode
        or "invalid tracker selection" not in redirected.stderr
    ):
        raise AssertionError(
            f"url accepted: {redirected.returncode} {redirected.stderr}"
        )
    if server.azure.calls:
        raise AssertionError("tj contacted Azure DevOps for a redirected selection")
    missing = tj(projects.azure, env, *args)
    if not missing.returncode or f"--field {name}=<{value}>" not in missing.stderr:
        raise AssertionError(f"missing field: {missing.returncode} {missing.stderr}")
    if server.azure.calls:
        raise AssertionError("tj contacted Azure DevOps for a draft missing a field")
    with_field = [*args, f"--field={name}={value}"]
    first = created(tj(projects.azure, env, *with_field), "created")
    (work,) = server.azure.items
    expected = f"azure-devops:dev.azure.com/{ORGANIZATION}:{work['id']}"
    if first["ref"] != expected or work["fields"].get(f"/fields/{path}") != value:
        raise AssertionError(f"unexpected Azure item {first}: {work}")
    if (
        work["fields"].get("/fields/System.Description")
        != "Counts drift<br>after sync."
    ):
        raise AssertionError(f"unexpected Azure description: {work['fields']}")
    again = created(tj(projects.azure, env, *with_field), "recorded")
    if again["ref"] != first["ref"]:
        raise AssertionError(f"the repeat returned {again['ref']}, not {first['ref']}")
    counts(server.azure, 1, 1, "Azure Boards")
    print(
        f"3. Azure Boards for a GitHub-hosted repo: a checked-in url and a missing "
        f"--field {name} refused before any request, created {first['ref']} "
        f"<{first['url']}>, then recorded it"
    )


def check_denied(projects: Projects, env: dict[str, str], server: Server) -> None:
    args = create_args("Denied first time", "Retry after access is granted.")
    server.github.mode = "deny"
    denied = tj(projects.github, env, *args)
    if not denied.returncode or "403" not in denied.stderr:
        raise AssertionError(f"denied write: {denied.returncode} {denied.stderr}")
    counts(server.github, 1, 2, "after a denied create")
    retry = created(tj(projects.github, env, *args), "created")
    if retry["ref"] != github_ref(2):
        raise AssertionError(f"the retry created {retry['ref']}")
    counts(server.github, 2, 3, "after the retry")
    print(f"4. denied write created nothing; the retry created {retry['ref']}")


def check_lost(projects: Projects, env: dict[str, str], server: Server) -> None:
    args = create_args("Reply lost in transit", "The create succeeded upstream.")
    server.github.mode = "lose"
    before = server.github.creates()
    lost = created(tj(projects.github, env, *args), "recovered")
    if lost["ref"] != github_ref(3) or server.github.creates() != before + 1:
        raise AssertionError(f"lost reply: {lost}, {server.github.creates()} creates")
    counts(server.github, 3, before + 1, "after a lost reply")
    print(f"5. lost reply recovered {lost['ref']} with one create")


def check_concurrent(projects: Projects, env: dict[str, str], server: Server) -> None:
    args = create_args("Two terminals at once", "Both retry the same request.")
    server.github.mode = "pause"
    before = server.github.creates()
    command = ["tj", *args]

    def start() -> subprocess.Popen[str]:
        return subprocess.Popen(
            command,
            cwd=projects.github,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
        )

    first = start()
    if not server.github.posting.wait(timeout=60):
        raise AssertionError("the first create never reached GitHub")
    second = start()
    time.sleep(3)
    if second.poll() is not None:
        raise AssertionError(
            f"the second terminal did not wait: {second.communicate()}"
        )
    server.github.release.set()
    records = []
    for process in (first, second):
        out, err = process.communicate(timeout=90)
        if process.returncode:
            raise AssertionError(f"concurrent create failed: {err}")
        records.append(json.loads(out))
    refs = {record["ref"] for record in records}
    if refs != {github_ref(4)} or server.github.creates() != before + 1:
        raise AssertionError(f"concurrent creates returned {records}")
    counts(server.github, 4, before + 1, "after concurrent creates")
    outcomes = sorted(str(record["outcome"]) for record in records)
    print(f"6. concurrent retry: both returned {github_ref(4)} ({', '.join(outcomes)})")


# Native hosts.


def spawn(
    host: Fixture, cwd: Path, env: dict[str, str], logs: Path
) -> pexpect.spawn[str]:
    terminal = pexpect.spawn(
        "tj",
        [host.name],
        cwd=str(cwd),
        env=env,
        encoding="utf-8",
        timeout=60,
        dimensions=(50, 150),
    )
    name = f"{len(list(logs.iterdir())):02d}-{host.name}.log"
    terminal.logfile_read = (logs / name).open("w", encoding="utf-8")
    return terminal


def converse(
    host: Fixture,
    project: Path,
    env: dict[str, str],
    server: Server,
    arguments: dict[str, object],
    logs: Path,
) -> Turn:
    """Prompt the host through `tj`; the model calls the item tool once."""
    turn = Turn(
        prompt=f"File the tracker item {uuid4().hex}",
        messages=host.messages_field,
        arguments=arguments,
        call_id=f"call_{uuid4().hex[:24]}",
    )
    with server.lock:
        server.turn = turn
    terminal = spawn(host, project, env, logs)
    try:
        terminal.expect_exact(host.prompt_marker, timeout=90)
        terminal.send(turn.prompt)
        terminal.expect_exact(turn.prompt.split()[-1])
        # Codex reads a keypress right after fast typing as part of a paste.
        for _ in range(3):
            time.sleep(1)
            terminal.send("\r")
            if turn.asked.wait(timeout=20):
                break
        else:
            raise AssertionError(f"{host.name} never asked for the test turn")
        if turn.problem:
            raise AssertionError(f"{host.name}: {turn.problem}")
        deadline = time.monotonic() + 90
        while not turn.answered.is_set():
            if time.monotonic() > deadline:
                raise AssertionError(
                    f"{host.name} sent no tool result: {terminal.before}"
                )
            with contextlib.suppress(pexpect.TIMEOUT):
                terminal.expect(APPROVAL, timeout=1)
                if host.name != Client.CODEX or TOOL not in str(terminal.before):
                    raise AssertionError(
                        f"{host.name} asked for an unexpected approval: "
                        f"{terminal.before}{terminal.after}"
                    )
                # Codex highlights "1. Allow": run the tool this once and continue.
                turn.approvals += 1
                terminal.send("\r")
        terminal.expect_exact(FINAL, timeout=30)
    finally:
        quit_host(terminal)
    return turn


def quit_host(terminal: pexpect.spawn[str]) -> None:
    """Exit as the developer would: Claude takes a second Ctrl-D within a moment."""
    if terminal.isalive():
        terminal.sendcontrol("d")
        time.sleep(0.3)
        terminal.sendcontrol("d")
        with contextlib.suppress(pexpect.TIMEOUT):
            terminal.expect(pexpect.EOF, timeout=15)
    terminal.close(force=True)


def record(turn: Turn) -> dict[str, object] | None:
    """The listener's JSON record inside a host's tool result, if the call succeeded."""
    return find_record(turn.result)


def find_record(value: object) -> dict[str, object] | None:
    if isinstance(value, str):
        try:
            return find_record(json.loads(value))
        except ValueError:
            return None
    if isinstance(value, dict):
        if "outcome" in value and "ref" in value:
            return value
        value = list(value.values())
    if isinstance(value, list):
        for item in value:
            if (found := find_record(item)) is not None:
                return found
    return None


def check_native(
    first: Fixture,
    second: Fixture,
    project: Path,
    env: dict[str, str],
    server: Server,
    tracker: Tracker,
    arguments: dict[str, object],
    logs: Path,
) -> None:
    items, creates = len(tracker.items), tracker.creates()
    turn = converse(first, project, env, server, arguments, logs)
    made = record(turn)
    if made is None or made["outcome"] != "created":
        raise AssertionError(f"{first.name} tool result: {turn.result}")
    counts(tracker, items + 1, creates + 1, f"{first.name}'s tool call")
    if made["ref"] != latest(tracker):
        raise AssertionError(f"{first.name} reported {made['ref']}, not the new item")
    repeat = converse(second, project, env, server, arguments, logs)
    counts(tracker, items + 1, creates + 1, f"{second.name}'s repeat")
    again = record(repeat)
    if again is None or again["outcome"] != "recorded" or again["ref"] != made["ref"]:
        raise AssertionError(f"{second.name} tool result: {repeat.result}")
    print(
        f"7. {first.name} {described(turn)} created {made['ref']}; "
        f"{second.name} {described(repeat)} returned it as recorded"
    )


def described(turn: Turn) -> str:
    how = "approved in the terminal" if turn.approvals else "pre-approved, no prompt"
    return f"tool {turn.tool} ({how})"


def check_native_no_selection(
    host: Fixture, project: Path, env: dict[str, str], server: Server, logs: Path
) -> None:
    calls = server.tracker_calls()
    turn = converse(host, project, env, server, {"title": "Nowhere native"}, logs)
    text = json.dumps(turn.result)
    if "selects no tracker" not in text or record(turn) is not None:
        raise AssertionError(f"{host.name} tool result without a selection: {text}")
    if isinstance(turn.result, dict) and turn.result.get("is_error") is False:
        raise AssertionError(f"{host.name} reported the refusal as a success: {text}")
    if server.tracker_calls() != calls:
        raise AssertionError("the tool contacted a tracker without a selection")
    print(f"8. {host.name} {described(turn)} returned an error: no tracker selected")


# Setup.


def projects(temp: Path, env: dict[str, str]) -> Projects:
    found = Projects(temp / "scratch", temp / "widget", temp / "boards")
    for root in (found.empty, found.github, found.azure):
        run(temp, env, "git", "init", "--quiet", str(root))
    write(
        found.github / ".tjentic/tracker.toml",
        f'[trackers.issues]\nprovider = "github"\nrepository = "{REPOSITORY}"\n'
        'create = "allow"\n',
    )
    # A GitHub-hosted repository whose project tracks its work in Azure Boards.
    run(
        found.azure,
        env,
        "git",
        "remote",
        "add",
        "origin",
        f"https://github.com/{REPOSITORY}.git",
    )
    name, path, value = FIELD
    write(
        found.azure / ".tjentic/tracker.toml",
        f'[trackers.boards]\nprovider = "azure-devops"\n'
        f'organization = "{ORGANIZATION}"\n'
        f'project = "{PROJECT}"\nwork_item_type = "{WORK_ITEM_TYPE}"\n'
        'create = "allow"\n'
        f'[trackers.boards.fields.{name}]\nfield = "{path}"\nvalues = ["{value}"]\n',
    )
    return found


def environment(temp: Path, server: Server, search_path: str) -> dict[str, str]:
    home, bin_dir = temp / "user", temp / "bin"
    write(bin_dir / "gh", GH.format(python=sys.executable, url=f"{server.url}/gh"))
    write(bin_dir / "az", AZ)
    for tool in ("gh", "az"):
        (bin_dir / tool).chmod(0o755)
    env = {
        "HOME": str(home),
        "XDG_STATE_HOME": str(home / ".local/state"),
        "XDG_CONFIG_HOME": str(home / ".config"),
        "XDG_DATA_HOME": str(home / ".local/share"),
        "XDG_CACHE_HOME": str(home / ".cache"),
        "LOCALAPPDATA": str(home / "AppData/Local"),
        "GH_CONFIG_DIR": str(home / ".config/gh"),
        "TMPDIR": str(temp),
        "PATH": f"{bin_dir}{os.pathsep}{search_path}",
        "LANG": "C.UTF-8",
        "TERM": "xterm-256color",
        "GIT_TERMINAL_PROMPT": "0",
        "GIT_CONFIG_NOSYSTEM": "1",
        "AZURE_DEVOPS_EXT_PAT": server.pat,
        # The user's own choice of organization URL, here the loopback stand-in.
        "TJ_AZURE_DEVOPS_URL": f"{server.url}/azure/{ORGANIZATION}",
    }
    for client in Client:
        client.fixture().configure(home, server.url, env)
    # Pre-approve only TJ's item tool in the disposable Claude profile. Codex cannot be
    # pre-approved: it rejects a config.toml table for a server `tj codex` defines on
    # its command line, so the developer's answer is given in the terminal instead.
    write(
        Path(env["CLAUDE_CONFIG_DIR"]) / "settings.json",
        json.dumps({"permissions": {"allow": [CLAUDE_TOOL]}}),
    )
    return env


def stop_strays(temp: Path) -> None:
    """Stop anything still running from the fixture, such as a killed host's monitor."""
    marker = str(temp).encode()
    for entry in Path("/proc").iterdir():
        if not entry.name.isdecimal() or int(entry.name) == os.getpid():
            continue
        with contextlib.suppress(OSError):
            if marker in (entry / "cmdline").read_bytes():
                os.kill(int(entry.name), signal.SIGKILL)


def live_databases() -> dict[Path, int | None]:
    """The developer's own workflow databases, which nothing here may open."""
    state = Path(os.environ.get("XDG_STATE_HOME") or Path.home() / ".local/state")
    found = {}
    for name in ("tjentic", "tjterm"):
        path = state / name / "workflows.sqlite3"
        found[path] = path.stat().st_mtime_ns if path.exists() else None
    return found


def verify(temp: Path, server: Server, logs: Path) -> None:
    env = environment(temp, server, os.environ["PATH"])
    found = projects(temp, env)
    codex, claude = Client.CODEX.fixture(), Client.CLAUDE.fixture()
    for host in (codex, claude):
        host.trust_projects(env, found.empty, found.github, found.azure)
    check_no_selection(found, env, server)
    check_github(found, env, server)
    check_azure(found, env, server)
    check_denied(found, env, server)
    check_lost(found, env, server)
    check_concurrent(found, env, server)
    check_native(
        claude,
        codex,
        found.github,
        env,
        server,
        server.github,
        {"title": "Native hosts share one item", "description": "Filed from Claude."},
        logs,
    )
    name, _, value = FIELD
    check_native(
        codex,
        claude,
        found.azure,
        env,
        server,
        server.azure,
        {
            "title": "Boards item from a native host",
            "description": "Filed from Codex.",
            "fields": {name: value},
        },
        logs,
    )
    check_native_no_selection(claude, found.empty, env, server, logs)
    database = Path(env["XDG_STATE_HOME"]) / "tjentic/workflows.sqlite3"
    if not database.is_file():
        raise AssertionError(f"tj kept its requests somewhere other than {database}")


def main() -> None:
    live = live_databases()
    with (
        tempfile.TemporaryDirectory(prefix="tj-items-") as directory,
        Server(f"fixture-pat-{uuid4().hex}") as server,
    ):
        temp = Path(directory)
        logs = Path(os.environ.get("TJ_ITEM_LOGS") or temp / "logs")
        logs.mkdir(parents=True, exist_ok=True)
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            verify(temp, server, logs)
        finally:
            stop_codex_daemon(temp / "user" / ".codex")
            stop_strays(temp)
            server.shutdown()
            worker.join()
            if os.environ.get("TJ_ITEM_LOGS"):
                (logs / "requests.json").write_text(
                    json.dumps(server.requests, indent=1), encoding="utf-8"
                )
    if live_databases() != live:
        raise AssertionError(f"a live workflow database changed: {live}")
    print("item creation verified: every tracker holds exactly the expected items")


if __name__ == "__main__":
    main()
