"""How this `tj` was installed, read from the install record uv and pip write."""

import json
import os
import re
from dataclasses import dataclass, field
from enum import Enum
from importlib.metadata import Distribution
from pathlib import Path
from typing import Self
from urllib.parse import urlsplit
from urllib.request import url2pathname

from tjentic.errors import TjenticError

HEAD = "HEAD"
_RECORD = "direct_url.json"
_COMMIT = re.compile(r"[0-9a-f]{40}")
_SHORT = 7
_PIN = re.compile(r"[0-9a-f]{7,40}")
_HOME = "https://github.com/tjentic/tjentic.git"


class InstallationError(TjenticError):
    """The install record can't be read."""


def short_commit(commit: str) -> str:
    """The first characters of `commit` that `tj` shows."""
    return commit[:_SHORT]


class Origin(Enum):
    """Where an install came from: is it kept current, and what `tj` says if not."""

    TRACKING = ("tracking", True, None)
    PINNED = (
        "pinned",
        False,
        "this build is pinned to {commit}, so it isn't updated. "
        "Install from main to follow it again.",
    )
    EDITABLE = ("editable", False, None)
    FOLDER = (
        "folder",
        False,
        "this build was installed from {location}, so it isn't kept up to date. "
        f"Install from {_HOME} to keep it current.",
    )
    UNRECORDED = (
        "unrecorded",
        False,
        "this build has no install record, so it isn't kept up to date. "
        f"Install from {_HOME} to keep it current.",
    )

    def __init__(self, label: str, checked: bool, notice: str | None) -> None:
        self.label = label
        self.checked = checked
        self.notice = notice


@dataclass(frozen=True, slots=True)
class Source:
    """A Git URL and the branch or tag an install follows, `HEAD` if none."""

    url: str
    revision: str

    def requirement(self, revision: str | None = None) -> str:
        """The `uv tool install` requirement for this source, at `revision` if given."""
        revision = revision or self.revision
        return f"git+{self.url}" if revision == HEAD else f"git+{self.url}@{revision}"


@dataclass(frozen=True, slots=True)
class Installation:
    """This `tj`: how it was installed, its commit and where it lives."""

    origin: Origin
    commit: str
    source: Source | None
    venv: Path
    scripts: Path
    distribution: Distribution = field(compare=False, repr=False)

    @classmethod
    def read(cls, distribution: Distribution, scripts: Path) -> Self:
        """Read `direct_url.json` from the distribution's metadata.

        A missing record is an `UNRECORDED` install, as from a package index. A record
        that can't be read raises `InstallationError`.
        """
        venv = scripts.parent
        try:
            text = distribution.read_text(_RECORD)
        except (OSError, ValueError) as error:
            # A record that isn't valid UTF-8 raises UnicodeDecodeError, a ValueError.
            raise InstallationError(f"can't read {_RECORD}: {error}") from error
        if text is None:
            return cls(Origin.UNRECORDED, "", None, venv, scripts, distribution)
        origin, commit, source = _parse(text)
        return cls(origin, commit, source, venv, scripts, distribution)

    def reread(self) -> Self:
        """This install as its record reads now, after any other `tj` changed it."""
        return type(self).read(self.distribution, self.scripts)

    @property
    def short(self) -> str:
        return short_commit(self.commit)

    @property
    def has_receipt(self) -> bool:
        """Whether uv's tool record is here, so `uv tool upgrade` can update this."""
        return (self.venv / "uv-receipt.toml").is_file()

    @property
    def launcher(self) -> Path:
        """The `tj` this install runs."""
        return self.scripts / ("tj.exe" if os.name == "nt" else "tj")

    def is_current(self, commit: str) -> bool:
        return self.commit == commit

    def notice(self) -> str | None:
        """What `tj` says before it starts on a build it doesn't keep current."""
        if self.origin.notice is None:
            return None
        location = _location(self.source.url) if self.source else ""
        return self.origin.notice.format(commit=self.short, location=location)


def _location(url: str) -> str:
    parts = urlsplit(url)
    return url2pathname(parts.path) if parts.scheme == "file" else url


def _parse(text: str) -> tuple[Origin, str, Source]:
    try:
        value = json.loads(text)
    except ValueError as error:
        raise InstallationError(f"{_RECORD} is not JSON: {error}") from error
    record = _mapping(value, _RECORD)
    url = _text(record, "url", _RECORD)
    vcs = record.get("vcs_info")
    if vcs is None:
        folder = _mapping(record.get("dir_info") or {}, "dir_info")
        origin = Origin.EDITABLE if folder.get("editable") is True else Origin.FOLDER
        return origin, "", Source(url, HEAD)
    info = _mapping(vcs, "vcs_info")
    if info.get("vcs") != "git":
        return Origin.FOLDER, "", Source(url, HEAD)
    commit = _text(info, "commit_id", "vcs_info")
    if not _COMMIT.fullmatch(commit):
        raise InstallationError(f"{_RECORD} holds commit {commit!r}, not a Git commit")
    revision = info.get("requested_revision")
    if revision is not None and not isinstance(revision, str):
        raise InstallationError(
            f"{_RECORD} holds a requested revision that is not text"
        )
    # A hex name could also be a branch, so only a commit's own prefix is a pin.
    pinned = (
        revision is not None
        and _PIN.fullmatch(revision) is not None
        and commit.startswith(revision)
    )
    return (
        Origin.PINNED if pinned else Origin.TRACKING,
        commit,
        Source(url, revision or HEAD),
    )


def _mapping(value: object, name: str) -> dict[str, object]:
    if not isinstance(value, dict):
        raise InstallationError(f"{name} is not an object")
    return {str(key): item for key, item in value.items()}


def _text(record: dict[str, object], key: str, name: str) -> str:
    value = record.get(key)
    if not isinstance(value, str) or not value:
        raise InstallationError(f"{name} has no {key}")
    return value
