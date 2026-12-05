import asyncio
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


def recipient_environment(
    environment: Mapping[str, str], session: UUID
) -> dict[str, str]:
    return HOST.child_environment(environment, session)


def history_path(location: Path, identity: UUID, root: Path) -> Path | None:
    # Older handoffs stored a predicted filename. Keep the original native profile.
    projects = location.parent.parent if location.suffix == ".jsonl" else location
    saved = claude.find_session(projects, identity, writing=True)
    if saved is None:
        return None
    if worktree(saved.directory) != root:
        raise TjenticError("The recipient is in a different worktree.")
    return saved.transcript


async def name_opened_tab(
    command: Sequence[str],
    session: UUID,
    title: str,
    environment: Mapping[str, str],
) -> None:
    """Nothing to do: Claude takes its name from its launch arguments."""


def check_recipient(
    command: Sequence[str], directory: Path, environment: Mapping[str, str]
) -> None:
    """The sender wrote the conventions file, so the plugins can have moved since."""
    expected = claude.conventions_arguments(
        claude.conventions_file(directory, environment)
    )
    passed = [arg for arg in command if arg.startswith(claude.CONVENTIONS_FLAG)]
    if passed != expected:
        raise TjenticError(
            "The selected conventions changed after this handoff was sent. Retry "
            "the handoff from the sender."
        )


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
    identity = UUID(target) if target else uuid4()
    projects = HOST.profile(environment) / "projects"
    saved = claude.find_session(projects, identity)
    if requested and saved is None:
        raise TjenticError(f"No unique saved Claude session matches {identity}.")
    directory = saved.directory if saved else root
    if saved and worktree(directory) != root:
        raise TjenticError("The recipient is in a different worktree.")
    conventions = await asyncio.to_thread(
        claude.conventions_file, directory, environment
    )
    return RecipientLaunch(
        identity,
        directory,
        projects,
        settings,
        (
            *options(watch, directory, identity),
            *claude.arguments(
                identity,
                resume=saved is not None,
                title=title,
                conventions=conventions,
            ),
            "--model",
            settings.model,
            "--effort",
            settings.effort,
            "--",
            assignment,
        ),
    )
