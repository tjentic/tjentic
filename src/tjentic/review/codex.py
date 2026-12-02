"""Codex's two review passes, headless with `codex exec`."""

import asyncio
import json
from collections.abc import Mapping
from pathlib import Path

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.review import process
from tjentic.review.checkout import Candidate
from tjentic.review.findings import SCHEMA, ReviewIncompleteError
from tjentic.sessions.codex import Model, connect
from tjentic.sessions.launch import ModelSettings

HOST = Host.CODEX


def model(settings: ModelSettings, environment: Mapping[str, str]) -> ModelSettings:
    """The lane's model family resolved to the newest release Codex offers."""
    try:
        family = Model(settings.model)
    except ValueError:
        return settings  # A lane that names a model takes it as named.

    async def resolve() -> str:
        async with connect(HOST.command(), environment=environment) as app:
            return await app.resolve_model(family)

    try:
        resolved = asyncio.run(resolve())
    except (OSError, TjenticError) as error:
        raise TjenticError(
            f"Codex can't run lane L4's {family} model: {error}"
        ) from error
    return ModelSettings(resolved, settings.effort)


# Read-only and never asking. Your config.toml stays out, and no session is saved.
_EXEC = ["-s", "read-only", "-a", "never", "exec"]


def _options(settings: ModelSettings, last: Path) -> list[str]:
    return [
        "--ephemeral",
        "--ignore-user-config",
        "-m",
        settings.model,
        "-c",
        f"model_reasoning_effort={json.dumps(settings.effort)}",
        "-o",
        str(last),
    ]


def _last(path: Path, what: str) -> str:
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as error:
        raise ReviewIncompleteError(f"Codex wrote no {what}.") from error
    if not text.strip():
        raise ReviewIncompleteError(f"Codex wrote no {what}.")
    return text


def native(
    worktree: Path,
    candidate: Candidate,
    folder: Path,
    settings: ModelSettings,
    environment: Mapping[str, str],
    timeout: float,
) -> str:
    """`codex exec review` of the whole range, as the text it ends with."""
    last = folder / "native.txt"
    process.run(
        [
            *HOST.command(),
            *_EXEC,
            "review",
            "--base",
            candidate.merge_base,
            *_options(settings, last),
        ],
        worktree,
        environment,
        timeout,
    )
    return _last(last, "review")


def judge(
    worktree: Path,
    prompt: str,
    folder: Path,
    settings: ModelSettings,
    environment: Mapping[str, str],
    timeout: float,
) -> object:
    """The second pass's findings, in `SCHEMA`. The prompt goes on standard input."""
    schema, last = folder / "schema.json", folder / "findings.json"
    schema.write_text(json.dumps(SCHEMA), encoding="utf-8")
    process.run(
        [
            *HOST.command(),
            *_EXEC,
            "--output-schema",
            str(schema),
            *_options(settings, last),
            "-",
        ],
        worktree,
        environment,
        timeout,
        stdin=prompt,
    )
    try:
        return json.loads(_last(last, "findings"))
    except json.JSONDecodeError as error:
        raise ReviewIncompleteError("Codex wrote unreadable findings.") from error
