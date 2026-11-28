from collections.abc import Callable, Mapping, Sequence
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


async def session_directory(
    identity: UUID,
    root: Path,
    command: Callable[[Host], Sequence[str]],
    environment: Mapping[str, str],
) -> Path:
    return claude.saved_session(identity, environment).directory


def history_path(location: Path, identity: UUID, root: Path) -> Path | None:
    # Older handoffs stored a predicted filename. Keep the original native profile.
    projects = location.parent.parent if location.suffix == ".jsonl" else location
    saved = claude.find_session(projects, identity, writing=True)
    if saved is None:
        return None
    if worktree(saved.directory) != root:
        raise TjenticError("The recipient is in a different worktree.")
    return saved.transcript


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
    projects = HOST.profile(environment) / "projects"
    saved = claude.find_session(projects, identity)
    if requested and saved is None:
        raise TjenticError(f"No unique saved Claude session matches {identity}.")
    directory = saved.directory if saved else root
    if saved and worktree(directory) != root:
        raise TjenticError("The recipient is in a different worktree.")
    return RecipientLaunch(
        identity,
        directory,
        projects,
        settings,
        (
            *options(watch, directory, identity),
            *claude.arguments(identity, resume=saved is not None),
            "--model",
            settings.model,
            "--effort",
            settings.effort,
            "--",
            assignment,
        ),
    )
