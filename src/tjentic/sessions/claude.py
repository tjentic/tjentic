import asyncio
import json
import subprocess
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from enum import StrEnum
from pathlib import Path
from uuid import UUID, uuid4

from tjentic import standards
from tjentic.errors import TjenticError
from tjentic.hosts.claude.watch import options
from tjentic.hosts.host import Host
from tjentic.sessions.lease import lease
from tjentic.watch.native import Watch

HANDOFF_HINT = (
    "When the user asks to hand off a task, run tj handoff 'TASK'. "
    "For a tracked item run tj handoff ITEM --next ACTION. "
    "Continue the user's other work here."
)

# TJ owns problem reporting, so Claude's vendor feedback tool stays out of every
# session. The `=` form keeps this variadic flag from swallowing a later argument.
DISALLOWED_TOOLS = "--disallowedTools=SendFeedback"


class Model(StrEnum):
    OPUS = "opus"
    SONNET = "sonnet"


@dataclass(frozen=True, slots=True)
class SavedSession:
    directory: Path
    transcript: Path


def arguments(session: UUID, *, resume: bool) -> list[str]:
    return [
        "--resume" if resume else "--session-id",
        str(session),
        # Rebuild the prompt even when Claude originally opened the conversation.
        "--system-prompt-snapshot",
        "off",
        DISALLOWED_TOOLS,
        "--append-system-prompt",
        HANDOFF_HINT,
    ]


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
        standards.verify(Host.CLAUDE, directory, environment)
        with held.terminal(
            [
                *command,
                *arguments(identity, resume=session_id is not None),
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


async def assess(
    command: Sequence[str],
    directory: Path,
    prompt: str,
    schema: object,
    settings: Model,
    *,
    effort: str,
    environment: Mapping[str, str],
) -> str:
    await asyncio.to_thread(standards.verify, Host.CLAUDE, directory, environment)
    process = await asyncio.create_subprocess_exec(
        *command,
        "-p",
        "--model",
        settings.value,
        "--effort",
        effort,
        "--output-format",
        "json",
        "--json-schema",
        json.dumps(schema),
        "--tools",
        "",
        DISALLOWED_TOOLS,
        "--no-session-persistence",
        "--max-turns",
        "1",
        cwd=directory,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        env={key: value for key, value in environment.items() if key != "CLAUDECODE"},
    )
    try:
        stdout, stderr = await asyncio.wait_for(
            process.communicate(prompt.encode()), timeout=90
        )
    except TimeoutError as error:
        raise TjenticError("Claude lane assessment timed out.") from error
    finally:
        if process.returncode is None:
            process.kill()
            await process.wait()
    if process.returncode:
        detail = stderr.decode(errors="replace")[-500:].strip()
        raise TjenticError(f"Claude lane assessment failed. {detail}")
    result: object = json.loads(stdout)
    if not isinstance(result, dict) or not isinstance(
        result.get("structured_output"), dict
    ):
        raise TjenticError("Claude returned an invalid lane assessment.")
    return json.dumps(result["structured_output"])
