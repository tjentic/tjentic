"""A loopback model that asks a real native client to invoke a particular MCP tool."""

import json
import threading
import time
from collections.abc import Iterator
from contextlib import contextmanager
from dataclasses import dataclass, field
from http.server import ThreadingHTTPServer
from typing import override
from uuid import uuid4

import pexpect

from native_hosts.claude import model as claude
from native_hosts.codex import model as codex
from native_hosts.registry import Fixture
from verify_native_recovery import ask
from verify_native_startup import Capture, Handler

RESPONSES = {"/v1/messages": claude.events, "/v1/responses": codex.events}


@contextmanager
def serving(server: ThreadingHTTPServer) -> Iterator[None]:
    with server:
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            yield
        finally:
            server.shutdown()
            worker.join()


def tool_output(value: object, call_id: str) -> object:
    """Find the host's result for the precise call issued on this turn."""
    if isinstance(value, dict):
        if value.get("type") in {"tool_result", "function_call_output"} and call_id in (
            value.get("tool_use_id"),
            value.get("call_id"),
        ):
            return value
        value = list(value.values())
    if isinstance(value, list):
        for entry in value:
            if (result := tool_output(entry, call_id)) is not None:
                return result
    return None


@dataclass(slots=True)
class Turn:
    tool: str
    arguments: dict[str, str]
    identity: str = field(default_factory=lambda: "call_" + uuid4().hex)
    sent: bool = False
    result: object = None
    finished: threading.Event = field(default_factory=threading.Event)


class Model(Capture):
    def __init__(self) -> None:
        self.turn: Turn | None = None
        super().__init__(ModelHandler)

    def invoke(
        self,
        terminal: pexpect.spawn[str],
        host: Fixture,
        tool: str,
        arguments: dict[str, str],
    ) -> object:
        turn = Turn(tool, arguments)
        self.prompt = ""
        self.turn = turn
        ask(terminal, host, self, f"Use the {tool} tool for this test.", ready=True)
        deadline = time.monotonic() + 45
        while not turn.finished.is_set():
            if time.monotonic() >= deadline:
                raise AssertionError(
                    f"{host.name} did not return {tool}: {terminal.before!r}"
                )
            # Terminal cursor escapes split some phrases in the native approval dialog.
            # Claude 2.1.296 also presents a notice for the local model endpoint
            # the first time a session uses a tool.
            choice = terminal.expect(
                [
                    r"Yes(,? (allow|proceed))?|Allow once|Run the tool and continue"
                    r"|Enter to continue · Esc to cancel",
                    pexpect.TIMEOUT,
                ],
                timeout=0.5,
            )
            if choice == 0:
                terminal.send("\r")
        return turn.result


class ModelHandler(Handler):
    server: Model

    @override
    def do_POST(self) -> None:
        packet = self.read_packet()
        if respond := RESPONSES.get(self.path.partition("?")[0]):
            server = self.server
            wanted = server.observe(packet)
            turn = server.turn
            call_id = None
            if turn:
                if (
                    turn.sent
                    and (result := tool_output(packet, turn.identity)) is not None
                ):
                    turn.result = result
                    turn.finished.set()
                elif wanted and not turn.sent:
                    turn.sent = True
                    call_id = turn.identity
            events = respond(
                turn.tool if turn else "",
                call_id,
                json.dumps(turn.arguments) if turn else "{}",
            )
            data = "".join(
                f"event: {name}\ndata: {json.dumps({'type': name, **body})}\n\n"
                for name, body in events
            ).encode()
            mime = "text/event-stream"
        else:
            data, mime = b"{}", "application/json"
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)
