"""Read the commit a Git source's branch or tag names now, with `git ls-remote`."""

import subprocess
from collections.abc import Mapping
from pathlib import Path

from tjentic.errors import TjenticError
from tjentic.update.installation import HEAD, Source

_TIMEOUT_SECONDS = 30


class SourceError(TjenticError):
    """The source's current commit can't be read, or it has no such branch or tag."""

    def __init__(self, message: str, *, revision_missing: bool = False) -> None:
        super().__init__(message)
        self.revision_missing = revision_missing


def head(source: Source, environment: Mapping[str, str], cwd: Path) -> str:
    """The commit `source`'s branch or tag names now. A branch wins over a tag.

    `git ls-remote` matches the end of a name, so the full names are asked for and
    only exact matches kept. An annotated tag is read through its `^{}` line, the
    commit it points to.
    """
    revision = source.revision
    if revision == HEAD:
        names = [HEAD]
    else:
        tag = f"refs/tags/{revision}"
        # In order of precedence: a branch, an annotated tag's commit, a plain tag.
        names = [f"refs/heads/{revision}", f"{tag}^{{}}", tag]
    try:
        result = subprocess.run(
            ["git", "ls-remote", source.url, *names],
            cwd=cwd,
            env=dict(environment),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=_TIMEOUT_SECONDS,
            check=False,
        )
    except subprocess.TimeoutExpired as error:
        raise SourceError(f"it took longer than {_TIMEOUT_SECONDS} seconds") from error
    except OSError as error:
        raise SourceError(f"git can't run: {error}") from error
    if result.returncode:
        raise SourceError(" ".join(result.stderr.split()).rstrip("."))
    found: dict[str, str] = {}
    for line in result.stdout.splitlines():
        commit, _, name = line.partition("\t")
        found[name] = commit
    for name in names:
        if name in found:
            return found[name]
    raise SourceError(
        f"{source.url} has no branch or tag named {revision}", revision_missing=True
    )
