"""Claude Code's two review passes, headless with `claude -p`."""

import json
from collections.abc import Mapping
from pathlib import Path

from tjentic.hosts.host import Host
from tjentic.review import process
from tjentic.review.checkout import Candidate
from tjentic.review.findings import SCHEMA, ReviewIncompleteError
from tjentic.sessions.launch import ModelSettings

HOST = Host.CLAUDE

# The project's own instructions load, while your settings, plugins and every hook stay
# out. No transcript is kept.
_ISOLATION = [
    "--output-format",
    "json",
    "--no-session-persistence",
    "--setting-sources",
    "project",
    "--settings",
    json.dumps({"disableAllHooks": True}),
    "--permission-mode",
    "dontAsk",
]
_READ_ONLY = "Read Grep Glob Bash(git diff:*) Bash(git show:*) Bash(git log:*)"


def model(settings: ModelSettings, environment: Mapping[str, str]) -> ModelSettings:
    """Claude takes the lane's model alias as it is."""
    return settings


def _result(output: str) -> dict[str, object]:
    try:
        result = json.loads(output)
    except json.JSONDecodeError as error:
        raise ReviewIncompleteError("Claude printed no readable result.") from error
    if not isinstance(result, dict):
        raise ReviewIncompleteError("Claude printed no readable result.")
    if result.get("subtype") != "success" or result.get("is_error") is not False:
        raise ReviewIncompleteError(
            f"Claude reported {result.get('subtype')!r}: {result.get('result')!r}"
        )
    return result


def _flags(settings: ModelSettings) -> list[str]:
    return ["--model", settings.model, "--effort", settings.effort, *_ISOLATION]


def native(
    worktree: Path,
    candidate: Candidate,
    folder: Path,
    settings: ModelSettings,
    environment: Mapping[str, str],
    timeout: float,
) -> str:
    """The built-in `code-review` of the whole range, as the text it returns."""
    output = process.run(
        [
            *HOST.command(),
            "-p",
            f"/code-review {settings.effort} {candidate.range}",
            *_flags(settings),
        ],
        worktree,
        environment,
        timeout,
    )
    text = _result(output).get("result")
    if not isinstance(text, str) or not text.strip():
        raise ReviewIncompleteError("Claude's code-review returned nothing.")
    return text


def judge(
    worktree: Path,
    prompt: str,
    folder: Path,
    settings: ModelSettings,
    environment: Mapping[str, str],
    timeout: float,
) -> object:
    """The second pass's findings, in `SCHEMA`. The prompt goes on standard input."""
    output = process.run(
        [
            *HOST.command(),
            "-p",
            "--json-schema",
            json.dumps(SCHEMA),
            "--allowedTools",
            _READ_ONLY,
            *_flags(settings),
        ],
        worktree,
        environment,
        timeout,
        stdin=prompt,
    )
    if "structured_output" not in (result := _result(output)):
        raise ReviewIncompleteError("Claude returned no structured findings.")
    return result["structured_output"]
