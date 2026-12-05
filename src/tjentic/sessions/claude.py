import json
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from enum import StrEnum
from pathlib import Path
from uuid import UUID, uuid4

from tjentic import folders, standards
from tjentic.errors import TjenticError
from tjentic.hosts.claude.watch import options
from tjentic.hosts.host import Host
from tjentic.sessions.lease import lease
from tjentic.title import MAX_LENGTH, MAX_WORDS
from tjentic.watch.native import Watch

HANDOFF_HINT = (
    "tj handoff opens work in a tab of its own: tj handoff 'TASK' --title 'TAB NAME' "
    "--lane LANE --reason 'WHY', or for a tracked item no session owns tj handoff "
    "ITEM --next ACTION --title 'TAB NAME' --lane LANE --reason 'WHY'. TAB NAME says "
    f"what the work is in at most {MAX_WORDS} words and {MAX_LENGTH} characters; TJ "
    "puts a GitHub item's reference before it. LANE is the agent:lanes skill's "
    "choice, L1 to L6: run it first. TJ sets the model and effort."
)

# The `=` form keeps this variadic flag from swallowing the next argument.
DISALLOW_VENDOR_FEEDBACK = "--disallowedTools=SendFeedback"
# Only `tj review` sets a pull request's `review` status. A guardrail, not a lock: the
# shell holds your gh login, and only TJ's own GitHub App will close that.
DISALLOW_STATUS = "--disallowedTools=Bash(gh api *statuses*)"
CONVENTIONS_FLAG = "--append-system-prompt-file="


class Model(StrEnum):
    OPUS = "opus"
    SONNET = "sonnet"
    FABLE = "fable"


@dataclass(frozen=True, slots=True)
class SavedSession:
    directory: Path
    transcript: Path


def arguments(
    session: UUID, *, resume: bool, title: str | None, conventions: Path | None
) -> list[str]:
    """`title` is the one TJ gave the session's tab, if it gave one, and `conventions`
    the file of the selected conventions, if the project selects any."""
    return [
        "--resume" if resume else "--session-id",
        str(session),
        # The session list and cross-session messages show the tab's name.
        # The `=` form keeps a title that starts with `-` a value.
        *([f"--name={title}"] if title else []),
        # Rebuild the prompt even when Claude originally opened the conversation.
        "--system-prompt-snapshot",
        "off",
        DISALLOW_VENDOR_FEEDBACK,
        DISALLOW_STATUS,
        "--append-system-prompt",
        HANDOFF_HINT,
        # A selection can pass the 128 KiB limit on one argument. Claude takes this
        # beside the hint above: CI's native recovery job requires both in a request.
        *conventions_arguments(conventions),
    ]


def conventions_arguments(conventions: Path | None) -> list[str]:
    return [f"{CONVENTIONS_FLAG}{conventions}"] if conventions else []


def conventions_file(directory: Path, environment: Mapping[str, str]) -> Path | None:
    """The file of the conventions a session in `directory` loads, checked as at
    launch. A project without a selection has none."""
    conventions = standards.conventions(Host.CLAUDE, directory, environment)
    if not conventions:
        return None
    return conventions.file(folders.state(environment) / "tjentic" / "conventions")


def launch(
    command: Sequence[str],
    session_id: UUID | None,
    environment: Mapping[str, str],
    *,
    watch: Watch,
) -> int:
    """Open a managed Claude terminal; a resumed one opens where Claude recorded it."""
    identity = session_id or uuid4()
    start = None if session_id else Path.cwd()
    with lease(watch, identity, environment, directory=start) as held:
        directory = held.directory
        conventions = conventions_file(directory, environment)
        with held.terminal(
            [
                *command,
                *arguments(
                    identity,
                    resume=session_id is not None,
                    title=held.title,
                    conventions=conventions,
                ),
                *options(watch, directory, identity),
            ],
            Host.CLAUDE.child_environment(environment, identity),
        ) as process:
            result = process.wait()
    return result if result >= 0 else 128 - result


def find_session(
    projects: Path, identity: UUID, *, writing: bool = False
) -> SavedSession | None:
    # Claude owns its project directory names, including shortening long paths.
    candidates = list(projects.glob(f"*/{identity}.jsonl"))
    if not candidates:
        return None
    if len(candidates) > 1:
        raise TjenticError(f"No unique saved Claude session matches {identity}.")
    history = candidates[0]
    try:
        stream = history.open("rb")
    except FileNotFoundError:
        return None
    with stream:
        for line in stream:
            if writing and not line.endswith(b"\n"):
                break
            try:
                record: object = json.loads(line)
            except (UnicodeDecodeError, ValueError):
                continue
            if not isinstance(record, dict) or record.get("sessionId") != str(identity):
                continue
            cwd = record.get("cwd")
            if isinstance(cwd, str) and Path(cwd).is_absolute():
                return SavedSession(Path(cwd).resolve(), history)
    if writing:
        # A live transcript can start with queue events before Claude records its cwd.
        return None
    raise TjenticError(f"No unique saved Claude session matches {identity}.")


def saved_session(identity: UUID, environment: Mapping[str, str]) -> SavedSession:
    session = find_session(Host.CLAUDE.profile(environment) / "projects", identity)
    if session is None:
        raise TjenticError(f"No unique saved Claude session matches {identity}.")
    return session
