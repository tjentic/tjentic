import asyncio
import json
import logging
import re
import subprocess
import sys
import threading
import time
from collections.abc import AsyncIterator, Callable, Mapping, Sequence
from contextlib import (
    AbstractAsyncContextManager,
    AsyncExitStack,
    asynccontextmanager,
    suppress,
)
from dataclasses import dataclass, field
from datetime import UTC, datetime
from enum import StrEnum
from importlib.metadata import version
from pathlib import Path
from typing import Self
from uuid import UUID

from tjentic import standards
from tjentic.errors import TjenticError
from tjentic.hosts.codex.options import interactive_options
from tjentic.hosts.codex.plugins import launch_options
from tjentic.hosts.host import Host
from tjentic.processes import children, kill_tree
from tjentic.sessions.launch import ModelSettings as ModelSettings
from tjentic.sessions.lease import Lease, lease
from tjentic.watch.native import DETACHED_CREATION, ListenerTimeoutError, Watch

_log = logging.getLogger(__name__)
_LAUNCH_LABEL = "TJ managed launch"
# How long a running new launch waits before its first look for its thread, and how
# long it waits again while nothing matches, doubling up to the limit. Once Codex has
# written the thread, the next look binds it. A hangup or terminate signal runs one
# more look. All the looking, which is stopping the running look, that last look and
# each one's app server, ends within `_SIGNAL_LOOK` seconds of the signal, and an app
# server still running then is killed.
_BIND_INTERVAL = 3.0
_BIND_LIMIT = 30.0
_SIGNAL_LOOK = 3.0
# How long a look may run without a signal before it is cancelled, which kills its
# app server, so a hung one can't hold the launcher.
_LOOK_LIMIT = 30.0
# How long a `sessions bind` may take, signal or not. The listener waits at most 10
# seconds for a busy store, so this is above that.
_BIND_TIMEOUT = 15.0


class Model(StrEnum):
    ASTRA = "astra"
    SOL = "sol"
    TERRA = "terra"
    LUNA = "luna"

    def release_of(self, slug: str) -> tuple[int, ...] | None:
        match = re.fullmatch(rf"gpt-(\d+(?:\.\d+)*)-{self.value}", slug)
        if match is None:
            return None
        return tuple(int(part) for part in match[1].split("."))


@dataclass(frozen=True)
class Session:
    id: UUID
    directory: Path
    title: str
    updated_at: datetime

    @classmethod
    def from_thread(cls, thread: object) -> Self:
        if not isinstance(thread, dict):
            raise TjenticError("Codex returned invalid thread metadata.")
        identity, cwd = thread.get("id"), thread.get("cwd")
        updated = thread.get("updatedAt")
        if not isinstance(identity, str) or not isinstance(cwd, str):
            raise TjenticError(
                "Codex returned a thread without an ID or working directory."
            )
        directory = Path(cwd)
        if "\x00" in cwd or not directory.is_absolute() or type(updated) is not int:
            raise TjenticError(
                "Codex returned an invalid working directory or timestamp."
            )
        try:
            session_id = UUID(identity)
        except ValueError as error:
            raise TjenticError("Codex returned an invalid session ID.") from error
        try:
            updated_at = datetime.fromtimestamp(updated, UTC)
        except (OSError, OverflowError, ValueError) as error:
            raise TjenticError(
                "Codex returned a timestamp outside the supported range."
            ) from error
        name = thread.get("name") or thread.get("preview")
        return cls(
            session_id, directory, name if isinstance(name, str) else "", updated_at
        )


@dataclass(frozen=True, slots=True)
class OpenedSession:
    session: Session
    settings: ModelSettings


@dataclass(frozen=True, slots=True)
class TerminalLaunch:
    arguments: tuple[str, ...]
    settings: ModelSettings


def _message(line: bytes) -> dict[str, object]:
    reply = json.loads(line)
    if not isinstance(reply, dict):
        raise TjenticError("Codex returned an invalid protocol message.")
    if "method" in reply and "id" in reply:
        raise TjenticError(f"Codex needs developer input for {reply['method']}.")
    return reply


def receipt(turns: list[object], prompt: str) -> str | None:
    for turn in reversed(turns):
        if not isinstance(turn, dict) or not isinstance(turn.get("items"), list):
            raise TjenticError("Cannot reconcile incomplete Codex history.")
        items = turn["items"]
        for entry in items:
            if not isinstance(entry, dict) or entry.get("type") != "userMessage":
                continue
            content = entry.get("content")
            if isinstance(content, list) and any(
                isinstance(part, dict)
                and part.get("type") == "text"
                and part.get("text") == prompt
                for part in content
            ):
                if turn.get("status") != "completed":
                    raise TjenticError(
                        f"Delivery found in a {turn.get('status')} Codex turn."
                    )
                for response in reversed(items):
                    if (
                        isinstance(response, dict)
                        and response.get("type") == "agentMessage"
                        and response.get("phase") != "commentary"
                        and isinstance(response.get("text"), str)
                    ):
                        return str(response["text"])
                raise TjenticError("Delivered turn has no final Codex reply.")
    return None


class Codex:
    """Query saved conversations through the local Codex app server."""

    def __init__(
        self,
        reader: asyncio.StreamReader,
        writer: asyncio.StreamWriter,
        environment: Mapping[str, str],
    ):
        self.environment = environment
        self.reader = reader
        self.writer = writer
        self.request_id = 0
        self._catalog: list[str] | None = None

    async def _model(self, family: Model | str) -> str:
        if not isinstance(family, Model):
            return family
        if self._catalog is None:
            self._catalog = await self._read_catalog()
        selected: str | None = None
        version: tuple[int, ...] = ()
        for slug in self._catalog:
            candidate = family.release_of(slug)
            if candidate is not None and candidate > version:
                selected, version = slug, candidate
        if selected is None:
            raise TjenticError(f"Codex did not report a versioned {family} model.")
        return selected

    async def _read_catalog(self) -> list[str]:
        params: dict[str, object] = {"includeHidden": False}
        models: list[str] = []
        cursors: set[str] = set()
        while True:
            page = await self.request("model/list", params)
            entries = page.get("data")
            if not isinstance(entries, list):
                raise TjenticError("Codex returned an invalid model catalog.")
            models.extend(
                entry["model"]
                for entry in entries
                if isinstance(entry, dict) and isinstance(entry.get("model"), str)
            )
            cursor = page.get("nextCursor")
            if cursor is None:
                return models
            if not isinstance(cursor, str) or not cursor or cursor in cursors:
                raise TjenticError("Invalid Codex model catalog cursor.")
            cursors.add(cursor)
            params["cursor"] = cursor

    async def request(
        self, method: str, params: dict[str, object]
    ) -> dict[str, object]:
        self.request_id += 1
        message = {"id": self.request_id, "method": method, "params": params}
        self.writer.write(json.dumps(message).encode() + b"\n")
        try:
            async with asyncio.timeout(60):
                await self.writer.drain()
                while line := await self.reader.readline():
                    reply = _message(line)
                    if reply.get("id") != self.request_id or "method" in reply:
                        continue
                    error = reply.get("error")
                    if isinstance(error, dict):
                        raise TjenticError(
                            f"Codex {method}: {error.get('message', 'failed')}"
                        )
                    result = reply.get("result")
                    if not isinstance(result, dict):
                        raise TjenticError(
                            f"Codex returned an invalid result for {method}."
                        )
                    return result
        except TimeoutError as error:
            raise TjenticError(f"Codex timed out during {method}.") from error
        except (OSError, ValueError) as error:
            raise TjenticError(f"Could not read Codex {method}: {error}") from error
        raise TjenticError(f"Codex exited before answering {method}.")

    async def find(self, session_id: UUID, *, workflow: bool = False) -> Session:
        params: dict[str, object] = {
            "currentAccountOnly": True,
            "modelProviders": [],
            "includedThreadIds": [str(session_id)],
            "limit": 1,
        }
        if workflow:
            params["sourceKinds"] = ["cli", "exec", "vscode", "appServer"]
        result = await self.request("thread/list", params)
        rows = result.get("data")
        if not isinstance(rows, list) or len(rows) != 1:
            raise TjenticError(
                f"No unique active-history Codex session matches {session_id}."
            )
        session = Session.from_thread(rows[0])
        if session.id != session_id:
            raise TjenticError(
                "Codex returned a different session for the requested ID."
            )
        return session

    async def create(
        self, directory: Path, model: Model | str, *, effort: str
    ) -> OpenedSession:
        await asyncio.to_thread(
            standards.verify, Host.CODEX, directory, self.environment
        )
        settings = ModelSettings(await self._model(model), effort)
        result = await self.request(
            "thread/start",
            {
                "cwd": str(directory),
                "model": settings.model,
                "config": {"model_reasoning_effort": settings.effort},
                "allowProviderModelFallback": False,
            },
        )
        if (result.get("model"), result.get("reasoningEffort")) != (
            settings.model,
            settings.effort,
        ):
            raise TjenticError("Codex did not apply the requested model and effort.")
        session = Session.from_thread(result.get("thread"))
        if session.directory.resolve() != directory:
            raise TjenticError(
                "Codex created a session outside the requested worktree."
            )
        return OpenedSession(session, settings)

    async def name(self, identity: UUID, title: str) -> None:
        await self.request(
            "thread/name/set", {"threadId": str(identity), "name": title}
        )

    async def read(self, identity: UUID) -> dict[str, object]:
        data = await self.request("thread/read", {"threadId": str(identity)})
        thread = data.get("thread")
        if not isinstance(thread, dict) or thread.get("id") != str(identity):
            raise TjenticError("Codex did not return the requested thread.")
        return thread

    async def transcript(self, identity: UUID) -> Path:
        thread = await self.read(identity)
        recorded = thread.get("path")
        if isinstance(recorded, str) and Path(recorded).is_absolute():
            return Path(recorded)
        raise TjenticError("Codex did not report the recipient's local transcript.")

    async def inject_handoff(self, identity: UUID) -> None:
        await self.request(
            "thread/inject_items",
            {
                "threadId": str(identity),
                "items": [
                    {
                        "type": "message",
                        "role": "developer",
                        "content": [{"type": "input_text", "text": _HANDOFF_HINT}],
                    }
                ],
            },
        )

    async def terminal_launch(
        self,
        directory: Path,
        model: Model | str,
        effort: str,
        prompt: str | None,
        recipient: UUID | None = None,
    ) -> TerminalLaunch:
        model_id = await self._model(model)
        args: tuple[str, ...] = (
            "--cd",
            str(directory),
            "--model",
            model_id,
            "-c",
            f"model_reasoning_effort={json.dumps(effort)}",
        )
        if recipient is not None:
            args = ("resume", *args, str(recipient))
        if prompt is not None:
            args = (*args, "--", prompt)
        return TerminalLaunch(args, ModelSettings(model_id, effort))

    async def acquire(self, identity: UUID, directory: Path) -> None:
        """Acquire the native writer before inspecting history or submitting a turn."""
        session = await self.find(identity, workflow=True)
        if session.directory.resolve() != directory or not directory.is_dir():
            raise TjenticError(
                f"Codex session {identity} has a different or missing directory."
            )
        await asyncio.to_thread(
            standards.verify, Host.CODEX, directory, self.environment
        )
        result = await self.request(
            "thread/resume",
            {"threadId": str(identity), "cwd": str(directory), "excludeTurns": True},
        )
        thread = result.get("thread")
        if not isinstance(thread, dict) or thread.get("id") != str(identity):
            raise TjenticError("Codex resumed a different thread.")
        if Path(str(result.get("cwd"))).resolve() != directory:
            raise TjenticError("The resumed Codex working directory has changed.")

    async def send(
        self,
        identity: UUID,
        delivery: str,
        prompt: str,
        settings: ModelSettings | None = None,
    ) -> None:
        params: dict[str, object] = {
            "threadId": str(identity),
            "clientUserMessageId": delivery,
            "input": [{"type": "text", "text": prompt}],
        }
        if settings is not None:
            params.update(model=settings.model, effort=settings.effort)
        reply = await self.request("turn/start", params)
        turn = reply.get("turn")
        if not isinstance(turn, dict) or not isinstance(turn.get("id"), str):
            raise TjenticError("Missing Codex turn ID.")
        while line := await self.reader.readline():
            msg = _message(line)
            if msg.get("method") == "turn/completed":
                event = msg.get("params")
                if isinstance(event, dict) and event.get("threadId") == str(identity):
                    completed = event.get("turn")
                    if (
                        isinstance(completed, dict)
                        and completed.get("id") == turn["id"]
                    ):
                        return
        raise TjenticError("Codex closed during the assignment.")

    async def received(self, identity: UUID, prompt: str) -> str | None:
        params: dict[str, object] = {
            "threadId": str(identity),
            "itemsView": "full",
            "limit": 8,
            "sortDirection": "desc",
        }
        cursors: set[str] = set()
        while True:
            page = await self.request("thread/turns/list", params)
            turns = page.get("data")
            if not isinstance(turns, list):
                raise TjenticError("Missing Codex turns.")
            reply = receipt(turns, prompt)
            if reply is not None:
                return reply
            cursor = page.get("nextCursor")
            if cursor is None:
                return None
            if not isinstance(cursor, str) or not cursor or cursor in cursors:
                raise TjenticError("Invalid Codex turn history cursor.")
            params["cursor"] = cursor
            cursors.add(cursor)


@asynccontextmanager
async def connect(
    command: Sequence[str],
    *,
    directory: Path | None = None,
    environment: Mapping[str, str],
    detach: bool = False,
    failed: Callable[[Exception], None] | None = None,
) -> AsyncIterator[Codex]:
    """Start an app server whose threads load the selection for `directory`.

    Omit it only for a server that reads saved threads and starts or resumes none.
    A `detach`ed server leads a session or process group of its own and, on Windows,
    has a console of its own, so a hangup, terminate signal or console close that
    reaches the caller's terminal doesn't kill it. Only a caller that ends the server
    itself on those signals should detach it. A cancel then kills the server and what
    it started at once, as does a teardown that outlasts 2 seconds, and what a server
    started is swept when the server ends, for a wrapper can exit and leave its child.
    A server that won't start is reported to `failed` before it is torn down, which a
    cancel can cut short.
    """
    selection = (
        await asyncio.to_thread(launch_options, directory, environment)
        if directory
        else []
    )
    process = await asyncio.create_subprocess_exec(
        *command,
        "app-server",
        *selection,
        env=environment,
        # A caller reports a missing session directory itself.
        cwd=directory if directory and directory.is_dir() else None,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        limit=32 * 1024 * 1024,
        start_new_session=detach,
        creationflags=DETACHED_CREATION if detach else 0,
    )
    assert process.stdout is not None and process.stdin is not None
    client = Codex(process.stdout, process.stdin, environment)
    try:
        try:
            await client.request(
                "initialize",
                {
                    "clientInfo": {
                        "name": "tjentic",
                        "title": "TJentic",
                        "version": version("tjentic"),
                    },
                    "capabilities": {"experimentalApi": True},
                },
            )
        except Exception as error:
            if failed is not None:
                failed(error)
            raise
        process.stdin.write(b'{"method":"initialized"}\n')
        yield client
    except asyncio.CancelledError:
        # A cancel is a caller's deadline passing: don't wait for the server.
        if detach:
            kill_tree(process, detached=True)
        raise
    finally:
        # While the server lives its children can be found, which they can't be once a
        # wrapper has exited.
        family = children(process) if detach else []
        process.stdin.close()
        try:
            await asyncio.wait_for(process.wait(), timeout=2)
        except TimeoutError:
            pass
        finally:
            # A cancel during the wait must not leave the server running.
            if process.returncode is None:
                kill_tree(process, detached=detach, family=family)
                await process.wait()
            elif detach:
                # A wrapper that exited can have left what it started.
                kill_tree(process, detached=True, family=family)
            if detach:
                await _drain(process)


async def _drain(process: asyncio.subprocess.Process) -> None:
    """Read a killed server's output to its end. That comes once nothing holds its pipe
    open, and closes the pipe's transport before the event loop does.
    """
    assert process.stdout is not None
    with suppress(TimeoutError, OSError, ValueError):
        await asyncio.wait_for(process.stdout.read(), timeout=0.5)


_HANDOFF_HINT = (
    "This TJ-enabled terminal supports task handoff: tj handoff 'TASK' --title "
    "'TAB NAME' --lane LANE --reason 'WHY' opens work in a tab of its own, as does "
    "tj handoff ITEM --next 'ACTION' --lane LANE --reason 'WHY' for a tracked "
    "item no session owns. LANE is the agent:lanes skill's choice, L1 to L6: run it "
    "first. TJ sets the model and effort. An accepted receipt transfers only ITEM. "
    "For an interrupted offer use tj handoff --retry TRANSFER_ID."
)


async def terminal(
    command: Sequence[str],
    identity: UUID | None,
    environment: Mapping[str, str],
    *,
    watch: Watch,
) -> int:
    """Open a managed Codex terminal; a resumed one opens where Codex recorded it."""
    start = None if identity else Path.cwd()
    started = int(time.time())
    with lease(watch, identity, environment, directory=start, codex=command) as held:
        directory = held.directory

        async with connect(
            command, directory=directory.resolve(), environment=environment
        ) as codex:
            if identity is not None:
                # Codex can replay the original startup instructions on exact resume.
                # Place the capability in the resumed context without a model turn.
                try:
                    await codex.acquire(identity, directory.resolve())
                except TjenticError as error:
                    if "already has an active writer" not in str(error):
                        raise
                    # Codex reports the writer, but cannot tell whether a native TUI
                    # has reattached through its picker without changing the thread.
                    raise TjenticError(
                        f"Codex already has session {identity} loaded, in another "
                        "Codex terminal or in its app-server daemon after that "
                        "terminal closed. Close the other terminal. If none is "
                        "open, run codex app-server daemon stop once no other "
                        "Codex work is running, then retry."
                    ) from error
                await codex.inject_handoff(identity)
                args = ["resume"]
            else:
                await asyncio.to_thread(
                    standards.verify, Host.CODEX, directory, environment
                )
                response = await codex.request("config/read", {"cwd": str(directory)})
                config = response.get("config")
                if not isinstance(config, dict):
                    raise TjenticError("Missing Codex configuration.")
                existing = config.get("developer_instructions") or ""
                if not isinstance(existing, str):
                    raise TjenticError("Invalid Codex developer instructions.")
                instructions = "\n\n".join(
                    part
                    for part in (
                        existing,
                        f"{_LAUNCH_LABEL} {held.launch}",
                        _HANDOFF_HINT,
                    )
                    if part
                )
                args = [
                    "-c",
                    "developer_instructions="
                    + json.dumps(instructions, ensure_ascii=False),
                ]
        args.extend(["--cd", str(directory)])
        if identity is not None:
            args.append(str(identity))
        selection = await asyncio.to_thread(launch_options, directory, environment)
        # From here a signal only wakes the loop: the launcher finishes binding, then
        # `held.signals.leave()` exits as the signal asks.
        loop = asyncio.get_running_loop()
        signalled = asyncio.Event()
        held.signals.wake = lambda: loop.call_soon_threadsafe(signalled.set)
        lookup = (
            _Lookup(command, environment, watch, held, started, instructions, signalled)
            if identity is None
            else None
        )
        argv = [*command, *interactive_options(watch, directory), *selection, *args]
        child_environment = Host.CODEX.child_environment(environment)
        looking: asyncio.Task[None] | None = None
        try:
            with held.terminal(argv, child_environment) as process:
                if lookup is not None:
                    looking = asyncio.create_task(lookup.bind_while_running())
                try:
                    result = await _exit_or_signal(process, signalled)
                    if result is None and lookup is not None and looking is not None:
                        # A signal came first: look before Codex is stopped.
                        await lookup.finish_looking(looking)
                        looking = None
                except BaseException:
                    # Not the normal end, such as a Ctrl+C: nobody waits on the look.
                    if lookup is not None and looking is not None:
                        await lookup.abandon(looking)
                    raise
            if lookup is not None and looking is not None:
                await lookup.finish_looking(looking)
        finally:
            if lookup is not None:
                # Codex has stopped, so what the looks found no longer lands on its
                # screen, and a Ctrl+C or an error still says what was recorded.
                lookup.report()
        held.signals.leave()
    assert result is not None
    return result if result >= 0 else 128 - result


async def _exit_or_signal(
    process: subprocess.Popen[bytes], signalled: asyncio.Event
) -> int | None:
    """Codex's exit status, or None if a signal reached the launcher first."""
    exited = asyncio.create_task(asyncio.to_thread(process.wait))
    hung = asyncio.create_task(signalled.wait())
    try:
        await asyncio.wait({exited, hung}, return_when=asyncio.FIRST_COMPLETED)
        return exited.result() if exited.done() else None
    finally:
        exited.cancel()
        hung.cancel()


def _has_launch_receipt(path: Path, instructions: str) -> bool:
    """Codex writes the launch's configured developer message to its own rollout."""
    label = _LAUNCH_LABEL.encode()
    try:
        with path.open("rb") as transcript:
            for line in transcript:
                if label not in line:
                    continue
                try:
                    record = json.loads(line)
                except ValueError:
                    continue
                match record:
                    case {
                        "type": "response_item",
                        "payload": {
                            "type": "message",
                            "role": "developer",
                            "content": list(blocks),
                        },
                    }:
                        if any(
                            isinstance(part, dict)
                            and part.get("type") == "input_text"
                            and part.get("text") == instructions
                            for part in blocks
                        ):
                            return True
                    case _:
                        continue
    except (ValueError, OSError):
        pass
    return False


async def _attested_threads(
    codex: Codex, directory: Path, started: int, instructions: str
) -> list[UUID]:
    """The threads this launch started, oldest first: Codex lists them newest first."""
    params: dict[str, object] = {
        "currentAccountOnly": True,
        "modelProviders": [],
        "sourceKinds": ["cli"],
        "cwd": [str(directory)],
        "limit": 50,
        "sortKey": "created_at",
        "sortDirection": "desc",
    }
    matches: list[UUID] = []
    cursors: set[str] = set()
    while True:
        page = await codex.request("thread/list", params)
        rows = page.get("data")
        if not isinstance(rows, list):
            raise TjenticError("Codex returned an invalid thread list.")
        for row in rows:
            if not isinstance(row, dict) or type(row.get("createdAt")) is not int:
                continue
            if row["createdAt"] < started:
                return matches[::-1]
            # Forks and subagents can inherit their parent's developer messages.
            if row.get("forkedFromId") or row.get("parentThreadId"):
                continue
            try:
                session = Session.from_thread(row)
            except TjenticError:
                continue
            path = row.get("path")
            if session.directory != directory or not isinstance(path, str):
                continue
            rollout = Path(path)
            if rollout.is_absolute() and await asyncio.to_thread(
                _has_launch_receipt, rollout, instructions
            ):
                matches.append(session.id)
        cursor = page.get("nextCursor")
        if cursor is None:
            return matches[::-1]
        if not isinstance(cursor, str) or not cursor or cursor in cursors:
            raise TjenticError("Invalid Codex thread list cursor.")
        cursors.add(cursor)
        params["cursor"] = cursor


@dataclass(slots=True)
class _Lookup:
    """What a new launch needs to look for the thread Codex started, and what the looks
    have to tell the user. Codex owns the terminal while it runs, so `report` says it
    once Codex has stopped.
    """

    command: Sequence[str]
    environment: Mapping[str, str]
    watch: Watch
    held: Lease
    started: int
    instructions: str
    signalled: asyncio.Event
    warnings: list[str] = field(default_factory=list)
    retrying: str | None = None
    refused: tuple[UUID, str] | None = None
    found: list[UUID] = field(default_factory=list)
    unsure: dict[asyncio.Task[None], UUID] = field(default_factory=dict)
    protected: set[asyncio.Task[None]] = field(default_factory=set)

    def connect(
        self, failed: Callable[[Exception], None]
    ) -> AbstractAsyncContextManager[Codex]:
        """An app server the launcher ends itself, so a signal to its terminal's group
        doesn't kill it. A server that won't start is reported to `failed`.
        """
        return connect(
            self.command, environment=self.environment, detach=True, failed=failed
        )

    def queue_failure(self, recording: UUID | None, error: BaseException) -> None:
        """Queue a failed look of the running look for `report`: a failed listing or
        start, or a bind of `recording` that was refused. A bind that timed out isn't
        refused, for its outcome is unknown, which `unsure` keeps.
        """
        reason = (
            f"it took more than {_LOOK_LIMIT:g} seconds"
            if isinstance(error, TimeoutError)
            else error
        )
        if recording is None:
            self.retrying = f"couldn't look for the new Codex thread: {reason}"
        elif not isinstance(error, ListenerTimeoutError):
            self.refused = (recording, f"couldn't record thread {recording}: {reason}")

    async def threads(self, codex: Codex) -> list[UUID]:
        """The threads this launch started. A listing that works means the looking no
        longer has trouble, so a queued retry has nothing left to say.
        """
        threads = await _attested_threads(
            codex, self.held.directory, self.started, self.instructions
        )
        self.retrying = None
        return threads

    async def record(self, thread: UUID) -> None:
        """Bind off the event loop, in at most `_BIND_TIMEOUT` seconds. A bind that
        starts before any signal is protected: a signal never cancels it, and
        `settle_protected` waits for it. A cancel that does reach a bind, a Ctrl+C or a
        signal's deadline for one that started after the signal, abandons it: its
        listener is killed, so no thread is left waiting on it. Every bind stays in
        `unsure` until it ends with a known outcome, so a bind that was abandoned or
        that timed out is reported as unconfirmed. Binding again is a retry.
        """
        stop = threading.Event()
        bind = asyncio.ensure_future(
            asyncio.to_thread(
                self.held.bind, self.watch, thread, timeout=_BIND_TIMEOUT, stop=stop
            )
        )
        self.unsure[bind] = thread
        if self.held.signals.first_at is None:
            self.protected.add(bind)
        bind.add_done_callback(self._settled)
        try:
            await asyncio.shield(bind)
        except asyncio.CancelledError:
            if bind.done() and not bind.cancelled() and bind.exception() is None:
                # The bind finished after all, so the look has what it came for.
                task = asyncio.current_task()
                if task is not None:
                    task.uncancel()
                return
            stop.set()
            raise

    async def abandon(self, looking: asyncio.Task[None]) -> None:
        """Give up on the running look, as a Ctrl+C does. Its bind is abandoned now, not
        when the loop closes, and its listener is gone before the ending is recorded.
        """
        looking.cancel()
        await asyncio.wait({looking}, timeout=1)
        binds = [bind for bind in self.unsure if not bind.done()]
        if binds:
            await asyncio.wait(binds, timeout=1)

    async def settle_protected(self) -> None:
        """Wait for the binds that started before a signal, each ending in at most
        `_BIND_TIMEOUT` seconds, so that no signal cancels a bind under way.
        """
        pending = {bind for bind in self.protected if not bind.done()}
        if pending:
            await asyncio.wait(pending)

    def _settled(self, bind: asyncio.Task[None]) -> None:
        """Read how a bind ended, so nobody leaves its exception unread. Unless the
        listener timed out, which leaves it unknown, the outcome is now known.
        """
        self.protected.discard(bind)
        error = None if bind.cancelled() else bind.exception()
        if not isinstance(error, ListenerTimeoutError):
            self.unsure.pop(bind, None)

    def could_not_look(self, reason: object) -> None:
        """Note that the last look failed: it left the thread unrecorded, or, when a
        look while Codex ran had recorded it, only the other threads unchecked. A bind
        whose outcome is unknown may yet have recorded it.
        """
        if self.held.session is not None:
            self.warn(
                f"could not check for other threads this launch started: {reason}"
            )
        elif self.unsure:
            threads = ", ".join(sorted({str(t) for t in self.unsure.values()}))
            self.warn(
                f"TJ couldn't confirm whether thread {threads} was recorded: {reason}"
            )
        else:
            self.warn(f"could not record the new Codex thread: {reason}")

    def warn(self, text: str) -> None:
        self.warnings.append(text)

    def retrieve(self, task: asyncio.Task[None]) -> None:
        """Note how a finished look failed, so its exception is never left unread."""
        if not task.cancelled() and (error := task.exception()) is not None:
            self.warn(f"looking for the new Codex thread failed: {error}")

    def report(self) -> None:
        """Say what the looks found wrong. A write to a closed tab is lost."""
        # What a later look made moot has nothing left to say.
        if self.held.session is None:
            if self.retrying is not None:
                _log.warning("%s", self.retrying)
            # A thread has one line: a bind of it that ended unknown replaces a refusal.
            if self.refused is not None and self.refused[0] not in self.unsure.values():
                _log.warning("%s", self.refused[1])
        for text in self.warnings:
            _log.warning("%s", text)
        others = [thread for thread in self.found if thread != self.held.session]
        if not others:
            return
        ids = ", ".join(map(str, others))
        if self.held.session is not None:
            started = "this launch started more threads than the one TJ tracks"
        elif self.unsure:
            started = (
                "TJ couldn't confirm which thread of this launch it tracks, and "
                "the threads below may include it"
            )
        else:
            started = "TJ didn't record any thread of this launch as its own"
        with suppress(OSError):
            print(
                f"tj: {started}. Untracked: {ids}. "
                "tj recover --resume <id> finds them.",
                file=sys.stderr,
            )

    async def within_deadline(self, task: asyncio.Task[None]) -> bool:
        """Wait for `task`, but only until `_SIGNAL_LOOK` seconds after a signal, or
        `_LOOK_LIMIT` seconds if none comes, though a signal that comes while a
        cancelled `task` is still ending applies its deadline too. At the deadline
        cancel `task`, which kills an app server it holds, and say whether it finished.
        A bind that started before a signal is waited for first, never cancelled. If
        this is cancelled itself, as by a Ctrl+C, `task` is cancelled too and given a
        second to end.
        """
        hung = asyncio.create_task(self.signalled.wait())
        try:
            await asyncio.wait(
                {task, hung}, timeout=_LOOK_LIMIT, return_when=asyncio.FIRST_COMPLETED
            )
            if not task.done() and not hung.done():
                await self.settle_protected()
                task.cancel()
                await asyncio.wait({task, hung}, return_when=asyncio.FIRST_COMPLETED)
            if not task.done():
                await asyncio.wait(
                    {task}, timeout=self.held.signals.time_left(_SIGNAL_LOOK)
                )
                if not task.done():
                    await self.settle_protected()
                    task.cancel()
                    await asyncio.wait({task})
            return not task.cancelled()
        except asyncio.CancelledError:
            task.cancel()
            await asyncio.wait({task}, timeout=1)
            raise
        finally:
            hung.cancel()

    async def finish_looking(self, looking: asyncio.Task[None]) -> None:
        """Stop the look that ran while Codex did, then look once more for the thread
        and name the others. A bind the running look has started is waited for, never
        cancelled by a signal, and if it recorded the thread the last look has no thread
        to bind. After a signal the looking, which is listing and the app server, ends
        within `_SIGNAL_LOOK` seconds of it, and anything unfinished is cancelled. A
        Ctrl+C that cuts any of this short is noted, so `report` says what was and
        wasn't recorded.
        """
        last: asyncio.Task[None] | None = None
        try:
            await self.settle_protected()
            looking.cancel()
            if await self.within_deadline(looking):
                self.retrieve(looking)
            last = asyncio.create_task(self.bind_new_thread())
            finished = await self.within_deadline(last)
        except asyncio.CancelledError:
            await self.abandon(looking)
            if last is None or not last.done() or last.cancelled():
                self.could_not_look("it was interrupted")
            raise
        if finished:
            self.retrieve(last)
        else:
            self.could_not_look("it ran out of time")

    async def bind_while_running(self) -> None:
        """Bind the launch's first thread once Codex has written it.

        The caller cancels this when Codex exits. A look, a bind or an app server that
        fails is replaced after the next wait. Starting the app server and listing the
        threads take at most `_LOOK_LIMIT` seconds together, and each later listing as
        long. Codex owns the terminal, so a failure is only queued, before the app
        server is torn down, for `report` to say after Codex has stopped unless a later
        look made it moot: a failed listing in `retrying`, which a working listing
        clears, and a refused bind in `refused`, which only recording the thread clears.
        The look after Codex exits is the fallback.
        """
        interval = _BIND_INTERVAL
        # A Codex that exits within one interval never starts a second server.
        await asyncio.sleep(interval)
        while True:
            try:
                async with AsyncExitStack() as stack:
                    codex: Codex | None = None
                    while True:
                        recording: UUID | None = None
                        try:
                            async with asyncio.timeout(_LOOK_LIMIT):
                                if codex is None:
                                    codex = await stack.enter_async_context(
                                        self.connect(
                                            lambda error: self.queue_failure(
                                                None, error
                                            )
                                        )
                                    )
                                threads = await self.threads(codex)
                            self.found = threads
                            if threads:
                                recording = threads[0]
                                await self.record(recording)
                                return
                        except (OSError, TjenticError, TimeoutError) as error:
                            self.queue_failure(recording, error)
                            raise
                        interval = min(interval * 2, _BIND_LIMIT)
                        await asyncio.sleep(interval)
            except (OSError, TjenticError, TimeoutError) as error:
                _log.debug("a look for the new Codex thread failed: %s", error)
            interval = min(interval * 2, _BIND_LIMIT)
            await asyncio.sleep(interval)

    async def bind_new_thread(self) -> None:
        """Bind the launch's first thread if the look while Codex ran didn't. The
        threads it found are noted before the bind, so a bind that fails or that a
        deadline cuts off still leaves them for `report` to name. A refused bind is
        queued as the running look's is, so one refused thread has one line however
        many binds were refused. A failure of the look itself, or of the app server's
        start, is kept before the app server's teardown, which a deadline can cancel,
        and the teardown comes after the work, which is done by then.
        """
        failure: Exception | None = None

        def started_badly(error: Exception) -> None:
            nonlocal failure
            failure = error

        finished = False
        recording: UUID | None = None
        try:
            async with self.connect(started_badly) as codex:
                try:
                    self.found = await self.threads(codex)
                    if self.found and self.held.session is None:
                        recording = self.found[0]
                        await self.record(recording)
                except (OSError, TjenticError) as error:
                    if (
                        recording is not None
                        and isinstance(error, TjenticError)
                        and not isinstance(error, ListenerTimeoutError)
                    ):
                        self.queue_failure(recording, error)
                    else:
                        failure = error
                finished = True
        except asyncio.CancelledError:
            # A deadline that fell in the teardown found the work done or failed.
            if not finished and failure is None:
                raise
        except (OSError, TjenticError) as error:
            failure = failure or error
        if failure is not None:
            self.could_not_look(failure)
