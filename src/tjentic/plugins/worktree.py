"""Decide which plugins a session in this checkout loads."""

from __future__ import annotations

import logging
import os
import subprocess
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import Self

from tjentic.errors import TjenticError
from tjentic.plugins.catalog import Catalog, ReadFile, Settings, read_file

type ReadSettings = Callable[[Path, Path, ReadFile], Settings]

_log = logging.getLogger(__name__)


@dataclass(frozen=True, slots=True)
class _Repository:
    root: Path
    environment: Mapping[str, str]

    @classmethod
    def discover(cls, directory: Path, environment: Mapping[str, str]) -> Self | None:
        result = subprocess.run(
            ["git", "rev-parse", "--show-toplevel"],
            cwd=directory,
            env={**environment, "LC_ALL": "C"},
            capture_output=True,
            check=False,
        )
        if not result.returncode:
            return cls(
                Path(os.fsdecode(result.stdout).rstrip("\r\n")).resolve(), environment
            )
        reason = os.fsdecode(result.stderr).strip()
        if reason.startswith("fatal: not a git repository (") or reason == (
            "fatal: this operation must be run in a work tree"
        ):
            return None
        raise TjenticError(f"Cannot identify the Git worktree in {directory}: {reason}")

    def git(self, *args: str, missing: bool = False) -> bytes:
        result = subprocess.run(
            ["git", "--no-replace-objects", "--literal-pathspecs", *args],
            cwd=self.root,
            # Reading a partial clone must never contact its promisor remote.
            env={
                **self.environment,
                "GIT_NO_LAZY_FETCH": "1",
                "GIT_ALLOW_PROTOCOL": "",
            },
            capture_output=True,
            check=False,
        )
        if missing and result.returncode == 1:
            return b""
        if result.returncode:
            reason = os.fsdecode(result.stderr).strip()
            raise TjenticError(
                f"Cannot read Git contributor policy in {self.root}: {reason}"
            )
        return result.stdout

    def merge_base(self, other: _Snapshot) -> _Snapshot | None:
        """Read the commit where this checkout and `other` parted, if they share one."""
        head = self.git(
            "rev-parse", "--verify", "--quiet", "HEAD^{commit}", missing=True
        ).strip()
        if not head:
            return None
        commit = self.git(
            "merge-base", head.decode("ascii"), other.commit, missing=True
        ).strip()
        return _Snapshot(self, "merge base", commit.decode("ascii")) if commit else None

    def main_worktree(self) -> Path:
        """The repository's main checkout, or this one when it has none."""
        record = self.git("worktree", "list", "--porcelain", "-z").partition(b"\0")[0]
        main = Path(os.fsdecode(record.removeprefix(b"worktree "))).resolve()
        return main if (main / ".git").exists() else self.root

    def default(self) -> _Snapshot | None:
        output = self.git(
            "for-each-ref",
            "--format=%(symref) %(objectname)",
            "refs/remotes/*/HEAD",
        )
        refs = dict(
            line.split()
            for line in os.fsdecode(output).splitlines()
            if line.startswith("refs/remotes/")
        )
        ref = next(
            (name for name in refs if name.startswith("refs/remotes/origin/")), None
        )
        if ref is None and len(refs) == 1:
            ref = next(iter(refs))
        if ref:
            # The local default branch may contain an adoption commit not pushed yet.
            local = "refs/heads/" + ref.split("/", 3)[3]
            commit = self.git(
                "rev-parse",
                "--verify",
                "--quiet",
                f"{local}^{{commit}}",
                missing=True,
            ).strip()
            if commit and not self.git(
                "rev-list",
                "--max-count=1",
                refs[ref],
                "--not",
                commit.decode("ascii"),
            ):
                return _Snapshot(self, local, commit.decode("ascii"))
            return _Snapshot(self, ref, refs[ref])

        # This ref always denotes the primary worktree, even from a detached sibling.
        commit = self.git(
            "rev-parse",
            "--verify",
            "--quiet",
            "main-worktree/HEAD^{commit}",
            missing=True,
        )
        return (
            _Snapshot(self, "primary worktree HEAD", commit.decode("ascii").strip())
            if commit
            else None
        )


@dataclass(frozen=True, slots=True)
class _Snapshot:
    repo: _Repository
    branch: str
    commit: str

    def read(self, path: Path) -> bytes | None:
        relative = path.relative_to(self.repo.root).as_posix()
        record = self.repo.git("ls-tree", "-z", self.commit, "--", relative)
        if not record:
            return None
        mode, kind, oid = record.split(b"\t", 1)[0].split()
        if kind != b"blob" or mode not in (b"100644", b"100755"):
            raise TjenticError(f"Expected a tracked file at {self.branch}:{relative}.")
        return self.repo.git("cat-file", "blob", oid.decode("ascii"))


@dataclass(frozen=True, slots=True)
class Selection:
    """What a session in one checkout loads.

    `root` is the checkout, when there is one. `dropped` names the plugins the
    checkout's own settings enable that the session must not load, and `added` the
    ones it loads that those settings lack. `redeclared` says a marketplace it loads
    from is declared differently there.
    """

    root: Path | None = None
    catalog: Catalog | None = None
    dropped: tuple[str, ...] = ()
    added: tuple[str, ...] = ()
    redeclared: bool = False

    @property
    def plugins(self) -> list[str]:
        return sorted(self.catalog.revisions) if self.catalog else []

    @property
    def matches_checkout(self) -> bool:
        """Whether the checkout's own settings already load exactly this."""
        return not (self.dropped or self.added or self.redeclared)

    def require_native(self) -> None:
        """Refuse a checkout that still selects its standards as Markdown files."""
        if (
            self.catalog is None
            and self.root
            and (self.root / ".tjentic" / "standards.toml").is_file()
        ):
            raise TjenticError(
                "This checkout selects Markdown files in .tjentic/standards.toml. "
                "Migrate to native SessionStart plugins before continuing."
            )


def session_selection(
    directory: Path, read_settings: ReadSettings, environment: Mapping[str, str]
) -> Selection:
    """Combine the default branch's selection with what this checkout added to it.

    The checkout's files are only read, so a branch cut before the selection changed
    still starts with the current plugins.
    """
    repo = _Repository.discover(directory, environment)
    if repo is None:
        return Selection()
    checkout = read_settings(repo.root, directory, read_file)
    default = checkout
    base: Settings | None = checkout
    if branch := repo.default():
        default = read_settings(repo.root, directory, branch.read)
        base = None
        try:
            if parted := repo.merge_base(branch):
                base = read_settings(repo.root, directory, parted.read)
        except TjenticError as error:
            _log.warning("keeping every plugin this checkout names: %s", error)
    catalog = Catalog.for_branch(
        repo.root,
        default=default,
        base=base,
        checkout=checkout,
        main_worktree=repo.main_worktree(),
    )
    loaded = frozenset(catalog.revisions if catalog else ())
    publishers = catalog.marketplaces if catalog else {}
    return Selection(
        repo.root,
        catalog,
        tuple(sorted(checkout.plugins - loaded)),
        tuple(sorted(loaded - checkout.plugins)),
        any(
            checkout.marketplaces.get(name) != publisher
            for name, publisher in publishers.items()
        ),
    )


def checkout_roots(directory: Path, environment: Mapping[str, str]) -> tuple[Path, ...]:
    """The root of this checkout, then of its repository's main worktree."""
    repo = _Repository.discover(directory, environment)
    return (repo.root, repo.main_worktree()) if repo else ()
