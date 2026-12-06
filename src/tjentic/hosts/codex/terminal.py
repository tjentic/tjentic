import asyncio
from collections.abc import Mapping, Sequence
from pathlib import Path
from uuid import UUID

from tjentic.errors import TjenticError
from tjentic.hosts.codex.options import interactive_options
from tjentic.hosts.codex.plugins import launch_options
from tjentic.hosts.host import Host
from tjentic.sessions import codex
from tjentic.sessions.launch import ModelSettings, RecipientLaunch
from tjentic.watch.native import Watch
from tjentic.workflows.checks import worktree

HOST = Host.CODEX


def recipient_environment(
    environment: Mapping[str, str], session: UUID
) -> dict[str, str]:
    return HOST.child_environment(environment)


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


async def name_opened_tab(
    command: Sequence[str],
    session: UUID,
    title: str,
    environment: Mapping[str, str],
) -> None:
    async with codex.connect(command, environment=environment) as client:
        await client.name(session, title)


def check_recipient(
    command: Sequence[str], directory: Path, environment: Mapping[str, str]
) -> None:
    codex.check_selection(directory, environment)


async def recipient(
    command: Sequence[str],
    root: Path,
    title: str,
    settings: ModelSettings,
    assignment: str,
    receiver: str | None,
    requested: str | None,
    environment: Mapping[str, str],
    watch: Watch,
) -> RecipientLaunch:
    target = receiver or requested
    directory = root
    if target:
        async with codex.connect(command, environment=environment) as client:
            session = await client.find(UUID(target), workflow=True)
        directory = session.directory.resolve()
        if worktree(directory) != root:
            raise TjenticError("The recipient is in a different worktree.")
    async with codex.connect(
        command, directory=directory, environment=environment
    ) as client:
        if target:
            await client.acquire(session.id, directory)
            model = settings.model
        else:
            opened = await client.create(root, settings.model, effort=settings.effort)
            session = opened.session
            # An empty Codex thread becomes durable when it receives a name.
            await client.name(session.id, title)
            model = opened.settings.model
        await client.inject_handoff(session.id)
        history = await client.transcript(session.id)
        invocation = await client.terminal_launch(
            directory, model, settings.effort, assignment, session.id
        )
    selection = await asyncio.to_thread(launch_options, directory, environment)
    return RecipientLaunch(
        session.id,
        directory,
        history,
        invocation.settings,
        (*interactive_options(watch, directory), *selection, *invocation.arguments),
    )
