"""The pull request, its comment and its `review` status, through your own `gh`."""

from __future__ import annotations

import json
import re
import subprocess
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path

from tjentic.errors import TjenticError
from tjentic.review.findings import State

CONTEXT = "review"
_OWNER_REPOSITORY = re.compile(r"([\w.-]+/[\w.-]+)#(\d+)")


@dataclass(frozen=True, slots=True)
class PullRequest:
    repository: str
    number: int
    url: str
    base_branch: str
    base_head: str
    head: str

    @property
    def clone_url(self) -> str:
        return f"https://github.com/{self.repository}.git"


def _gh(
    directory: Path,
    environment: Mapping[str, str],
    args: Sequence[str],
    *,
    stdin: str | None = None,
) -> str:
    try:
        result = subprocess.run(
            ["gh", *args],
            cwd=directory,
            env=environment,
            input=stdin,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            check=False,
            timeout=60,
        )
    except (OSError, subprocess.TimeoutExpired) as error:
        raise TjenticError(f"gh {args[0]} failed: {error}") from error
    if result.returncode:
        raise TjenticError(f"gh {' '.join(args[:2])} failed: {result.stderr.strip()}")
    return result.stdout


def _object(text: str, what: str) -> dict[str, object]:
    try:
        value = json.loads(text)
    except json.JSONDecodeError as error:
        raise TjenticError(f"gh returned unreadable {what}.") from error
    if not isinstance(value, dict):
        raise TjenticError(f"gh returned unreadable {what}.")
    return value


def _string(row: Mapping[str, object], key: str) -> str:
    value = row.get(key)
    if not isinstance(value, str) or not value:
        raise TjenticError(f"gh returned a pull request without {key}.")
    return value


def read(
    reference: str, directory: Path, environment: Mapping[str, str]
) -> PullRequest:
    """The pull request a number, `#N`, `owner/repo#N` or URL names.

    A number or `#N` is a pull request of the repository `directory` is a clone of.
    """
    args = ["pr", "view"]
    if named := _OWNER_REPOSITORY.fullmatch(reference):
        args += [named[2], "--repo", named[1]]
    else:
        args.append(reference.removeprefix("#"))
    fields = "number,url,baseRefName,baseRefOid,headRefOid"
    row = _object(
        _gh(directory, environment, [*args, "--json", fields]), "a pull request"
    )
    url = _string(row, "url")
    match = re.fullmatch(r"https://github\.com/([^/]+/[^/]+)/pull/(\d+)", url)
    if match is None:
        raise TjenticError(f"{url} is not a GitHub pull request.")
    return PullRequest(
        match[1],
        int(match[2]),
        url,
        _string(row, "baseRefName"),
        _string(row, "baseRefOid"),
        _string(row, "headRefOid"),
    )


def repository_of(directory: Path, environment: Mapping[str, str]) -> str:
    """The `owner/name` GitHub gives the clone `directory` is in, after any rename."""
    row = _object(
        _gh(directory, environment, ["repo", "view", "--json", "nameWithOwner"]),
        "a repository",
    )
    return _string(row, "nameWithOwner")


def comment(
    pull: PullRequest, body: str, directory: Path, environment: Mapping[str, str]
) -> str:
    """Post `body` as a new comment on the pull request, and return its URL."""
    path = f"repos/{pull.repository}/issues/{pull.number}/comments"
    row = _object(
        _gh(directory, environment, ["api", path, "-F", "body=@-"], stdin=body),
        "a comment",
    )
    return _string(row, "html_url")


def set_status(
    pull: PullRequest,
    commit: str,
    state: State,
    description: str,
    target: str,
    directory: Path,
    environment: Mapping[str, str],
) -> None:
    """Set the `review` status of one commit."""
    _gh(
        directory,
        environment,
        [
            "api",
            f"repos/{pull.repository}/statuses/{commit}",
            "-f",
            f"state={state}",
            "-f",
            f"context={CONTEXT}",
            "-f",
            f"description={description}",
            "-f",
            f"target_url={target}",
        ],
    )
