"""The commits a review covers, and the detached checkout of its head."""

from __future__ import annotations

import os
import re
import shutil
import subprocess
from collections.abc import Iterator, Mapping
from contextlib import contextmanager, suppress
from dataclasses import dataclass
from pathlib import Path

from tjentic.errors import TjenticError
from tjentic.git_environment import without_git_location
from tjentic.review.findings import ReviewIncompleteError

_COMMIT = re.compile(r"[0-9a-f]{40}")


@dataclass(frozen=True, slots=True)
class Candidate:
    """A pull request's whole change: its merge base with its base, and its head."""

    merge_base: str
    head: str

    def __post_init__(self) -> None:
        for commit in (self.merge_base, self.head):
            if not _COMMIT.fullmatch(commit):
                raise TjenticError(f"{commit!r} is not a full commit ID.")

    @property
    def range(self) -> str:
        return f"{self.merge_base}..{self.head}"

    @property
    def short_range(self) -> str:
        return f"{self.merge_base[:7]}..{self.head[:7]}"


def _git(directory: Path, environment: Mapping[str, str], *args: str) -> str:
    try:
        result = subprocess.run(
            ["git", *args],
            cwd=directory,
            env={**without_git_location(environment), "GIT_TERMINAL_PROMPT": "0"},
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            check=False,
            timeout=600,
        )
    except (OSError, subprocess.TimeoutExpired) as error:
        raise TjenticError(f"git {args[0]} failed: {error}") from error
    if result.returncode:
        raise TjenticError(f"git {args[0]} failed: {result.stderr.strip()}")
    return result.stdout.strip()


def clone_root(directory: Path, environment: Mapping[str, str]) -> Path:
    """The top of the clone `directory` is in."""
    return Path(_git(directory, environment, "rev-parse", "--show-toplevel"))


def fetch(
    clone: Path,
    url: str,
    number: int,
    base_head: str,
    head: str,
    environment: Mapping[str, str],
) -> Candidate:
    """Fetch a pull request's head and its base branch's head from `url`, not a remote.

    `base_head` and `head` are the commits GitHub reported, so the merge base never
    depends on the clone's own branches. A clone's `origin` can be stale, so the
    repository's own URL is the source. The pull request's head must still be the one
    GitHub reported. Only the two commits are fetched, and the clone's `FETCH_HEAD`
    is left alone.
    """
    listed = _git(
        clone, environment, "ls-remote", "--", url, f"refs/pull/{number}/head"
    )
    current = listed.split("\t", 1)[0]
    if current != head:
        raise TjenticError(
            f"Pull request {number} moved while TJ fetched it: GitHub reported "
            f"{head}, the repository now has {current or 'nothing'}. Run tj review "
            "again."
        )
    _git(
        clone,
        environment,
        "fetch",
        "--quiet",
        "--no-tags",
        "--no-write-fetch-head",
        "--",
        url,
        head,
        base_head,
    )
    try:
        merge_base = _git(clone, environment, "merge-base", base_head, head)
    except TjenticError as error:
        raise TjenticError(
            f"The pull request's head {head} and its base {base_head} share no "
            "history, so there is no range to review."
        ) from error
    return Candidate(merge_base, head)


@contextmanager
def checkout(
    clone: Path, candidate: Candidate, folder: Path, environment: Mapping[str, str]
) -> Iterator[Path]:
    """A new worktree of `clone`, detached at the head, removed when the block ends.

    Removal is best effort, so it never hides the review's own result or error.
    """
    folder.parent.mkdir(parents=True, exist_ok=True)
    _git(
        clone,
        environment,
        "worktree",
        "add",
        "--quiet",
        "--detach",
        os.fspath(folder),
        candidate.head,
    )
    try:
        yield folder
    finally:
        try:
            _git(clone, environment, "worktree", "remove", "--force", os.fspath(folder))
        except TjenticError:
            shutil.rmtree(folder, ignore_errors=True)
            with suppress(TjenticError):
                _git(clone, environment, "worktree", "prune")


def changed_paths(
    worktree: Path, candidate: Candidate, environment: Mapping[str, str]
) -> tuple[str, ...]:
    """Every path the range touches; a rename lists its old path and its new one."""
    listed = _git(
        worktree,
        environment,
        "diff",
        "--name-only",
        "--no-renames",
        "-z",
        candidate.range,
    )
    return tuple(path for path in listed.split("\0") if path)


def read_at(
    worktree: Path, commit: str, path: str, environment: Mapping[str, str]
) -> str | None:
    """A file's text at `commit`, or None when the commit has no such file."""
    try:
        return _git(worktree, environment, "show", f"{commit}:{path}")
    except TjenticError:
        if _git(worktree, environment, "ls-tree", "--name-only", commit, "--", path):
            raise
        return None


def require_unchanged(
    worktree: Path, candidate: Candidate, environment: Mapping[str, str]
) -> None:
    """Fail the review when a reviewer moved or wrote to the checkout."""
    try:
        head = _git(worktree, environment, "rev-parse", "HEAD")
        status = _git(worktree, environment, "status", "--porcelain", "-uall")
    except TjenticError as error:
        raise ReviewIncompleteError(f"Could not read the checkout: {error}") from error
    if head != candidate.head or status:
        raise ReviewIncompleteError(
            "The reviewer changed the checkout, so its result can't be trusted."
        )
