import asyncio
import json
import subprocess
from collections.abc import AsyncIterator, Sequence
from contextlib import asynccontextmanager
from dataclasses import dataclass
from datetime import UTC, datetime
from importlib.metadata import version
from pathlib import Path
from typing import Self
from uuid import UUID

from tjterm.errors import TjtermError
from tjterm.workspaces import Workspace


@dataclass(frozen=True)
class Session:
    id: UUID
    directory: Path
    title: str
    updated_at: datetime

    @classmethod
    def from_thread(cls, thread: object) -> Self:
        if not isinstance(thread, dict):
            raise TjtermError("Codex returned invalid thread metadata.")
        identity, cwd = thread.get("id"), thread.get("cwd")
        updated = thread.get("updatedAt")
        if not isinstance(identity, str) or not isinstance(cwd, str):
            raise TjtermError(
                "Codex returned a thread without an ID or working directory."
            )
        directory = Path(cwd)
        if "\x00" in cwd or not directory.is_absolute() or type(updated) is not int:
            raise TjtermError(
                "Codex returned an invalid working directory or timestamp."
            )
        try:
            session_id = UUID(identity)
        except ValueError as error:
            raise TjtermError("Codex returned an invalid session ID.") from error
        try:
            updated_at = datetime.fromtimestamp(updated, UTC)
        except (OSError, OverflowError, ValueError) as error:
            raise TjtermError(
                "Codex returned a timestamp outside the supported range."
            ) from error
        name = thread.get("name") or thread.get("preview")
        return cls(
            session_id, directory, name if isinstance(name, str) else "", updated_at
        )


class Codex:
    """Query saved conversations through the local Codex app server."""

    def __init__(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter):
        self.reader = reader
        self.writer = writer
        self.request_id = 0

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
                    reply = json.loads(line)
                    if not isinstance(reply, dict):
                        raise TjtermError("Codex returned an invalid protocol message.")
                    if reply.get("id") != self.request_id or "method" in reply:
                        continue
                    error = reply.get("error")
                    if isinstance(error, dict):
                        raise TjtermError(
                            f"Codex {method}: {error.get('message', 'failed')}"
                        )
                    result = reply.get("result")
                    if not isinstance(result, dict):
                        raise TjtermError(
                            f"Codex returned an invalid result for {method}."
                        )
                    return result
        except TimeoutError as error:
            raise TjtermError(f"Codex timed out during {method}.") from error
        except (OSError, ValueError) as error:
            raise TjtermError(f"Could not read Codex {method}: {error}") from error
        raise TjtermError(f"Codex exited before answering {method}.")

    async def search(
        self, query: str, workspace: Workspace | None, limit: int
    ) -> list[Session]:
        method = "thread/search" if query else "thread/list"
        params: dict[str, object] = {
            "currentAccountOnly": True,
            "limit": 50,
            "sortKey": "updated_at",
            "sortDirection": "desc",
        }
        if query:
            params["searchTerm"] = query
        else:
            params["modelProviders"] = []
        sessions: list[Session] = []
        cursors: set[str] = set()
        seen: set[UUID] = set()
        while True:
            result = await self.request(method, params)
            rows = result.get("data")
            if not isinstance(rows, list):
                raise TjtermError(f"Codex returned an invalid page for {method}.")
            for row in rows:
                thread = row.get("thread") if query and isinstance(row, dict) else row
                session = Session.from_thread(thread)
                if session.id in seen:
                    continue
                seen.add(session.id)
                if workspace is None or workspace.contains(session.directory):
                    sessions.append(session)
                    if len(sessions) == limit:
                        return sessions
            cursor = result.get("nextCursor")
            if cursor is None:
                return sessions
            if not isinstance(cursor, str) or not cursor or cursor in cursors:
                raise TjtermError(
                    "Codex returned an invalid or repeated history cursor."
                )
            cursors.add(cursor)
            params["cursor"] = cursor

    async def find(self, session_id: UUID) -> Session:
        result = await self.request(
            "thread/list",
            {
                "currentAccountOnly": True,
                "modelProviders": [],
                "includedThreadIds": [str(session_id)],
                "limit": 1,
            },
        )
        rows = result.get("data")
        if not isinstance(rows, list) or len(rows) != 1:
            raise TjtermError(
                f"No unique active-history Codex session matches {session_id}."
            )
        session = Session.from_thread(rows[0])
        if session.id != session_id:
            raise TjtermError(
                "Codex returned a different session for the requested ID."
            )
        return session


@asynccontextmanager
async def connect(command: Sequence[str]) -> AsyncIterator[Codex]:
    process = await asyncio.create_subprocess_exec(
        *command,
        "app-server",
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        limit=32 * 1024 * 1024,
    )
    assert process.stdout is not None and process.stdin is not None
    client = Codex(process.stdout, process.stdin)
    try:
        await client.request(
            "initialize",
            {
                "clientInfo": {
                    "name": "tjterm",
                    "title": "TJ Term",
                    "version": version("tjterm"),
                },
                "capabilities": {"experimentalApi": True},
            },
        )
        process.stdin.write(b'{"method":"initialized"}\n')
        yield client
    finally:
        process.stdin.close()
        try:
            await asyncio.wait_for(process.wait(), timeout=2)
        except TimeoutError:
            if process.returncode is None:
                process.kill()
            await process.wait()
