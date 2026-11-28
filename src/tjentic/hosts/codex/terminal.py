import asyncio
from collections.abc import Callable, Mapping, Sequence
from pathlib import Path
from uuid import UUID

from tjentic.errors import SessionNotFoundError, TjenticError
from tjentic.hosts.codex.watch import options
from tjentic.hosts.host import Host
from tjentic.sessions import codex
from tjentic.sessions.launch import ModelSettings, RecipientLaunch
from tjentic.watch.native import Watch
from tjentic.workflows.checks import worktree

HOST = Host.CODEX


async def session_directory(
    identity: UUID,
    root: Path,
    command: Callable[[Host], Sequence[str]],
    environment: Mapping[str, str],
) -> Path:
    async with codex.connect(
        command(HOST), directory=root, environment=environment
    ) as client:
        session = await client.find(identity, workflow=True)
        return session.directory.resolve()


def history_path(location: Path, identity: UUID, root: Path) -> Path:
    return location


def launch(
    command: Sequence[str],
    session_id: UUID | None,
    environment: Mapping[str, str],
    *,
    watch: Watch,
) -> int:
    return asyncio.run(codex.terminal(command, session_id, environment, watch=watch))


async def recipient(
    command: Sequence[str],
    root: Path,
    name: str,
    settings: ModelSettings,
    assignment: str,
    receiver: str | None,
    requested: str | None,
    environment: Mapping[str, str],
    watch: Watch,
) -> RecipientLaunch:
    target = receiver or requested
    directory = root
    async with codex.connect(
        command, directory=root, environment=environment
    ) as client:
        if target:
            identity = UUID(target)
            try:
                session = await client.find(identity, workflow=True)
            except SessionNotFoundError:
                if requested or not receiver:
                    raise
                session = await client.unsubmitted_recipient(identity)
            directory = session.directory.resolve()
            if worktree(directory) != root:
                raise TjenticError("The recipient is in a different worktree.")
            await client.acquire_session(session, directory)
            model = settings.model
        else:
            opened = await client.create(root, settings.model, effort=settings.effort)
            session = opened.session
            # An empty Codex thread becomes durable when it receives a name.
            await client.name(session.id, name[:64])
            model = opened.settings.model
        history = await client.transcript(session.id)
        if receiver:
            await client.inject_handoff(session.id, prepared_history=history)
        else:
            await client.inject_handoff(session.id)
        invocation = await client.terminal_launch(
            directory, model, settings.effort, assignment, session.id
        )
    return RecipientLaunch(
        session.id,
        directory,
        history,
        invocation.settings,
        (*options(watch, directory), *invocation.arguments),
    )
