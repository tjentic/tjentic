from collections.abc import Mapping, Sequence
from pathlib import Path
from uuid import UUID, uuid4

from tjentic.errors import TjenticError
from tjentic.hosts.claude.watch import options
from tjentic.hosts.host import Host
from tjentic.sessions import claude
from tjentic.sessions.claude import launch as launch
from tjentic.sessions.launch import ModelSettings, RecipientLaunch
from tjentic.watch.native import Watch
from tjentic.workflows.checks import worktree

HOST = Host.CLAUDE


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
    identity = UUID(target) if target else uuid4()
    directory = root
    history = claude.transcript(root, identity, environment)
    resume = history.is_file()
    if requested:
        saved = claude.saved_session(identity, environment)
        if worktree(saved.directory) != root:
            raise TjenticError("The recipient is in a different worktree.")
        directory, history, resume = saved.directory, saved.transcript, True
    return RecipientLaunch(
        identity,
        directory,
        history,
        settings,
        (
            *options(watch, directory, identity),
            *claude.arguments(identity, resume=resume),
            "--model",
            settings.model,
            "--effort",
            settings.effort,
            "--",
            assignment,
        ),
    )
