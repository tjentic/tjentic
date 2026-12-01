"""Decide which plugins a session in this checkout loads, and find its worktrees."""

from __future__ import annotations

import os
import subprocess
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import Self

from tjentic.errors import TjenticError
from tjentic.plugins.catalog import Catalog, ReadFile, read_file

type Select = Callable[[Path, Path, ReadFile], Catalog | None]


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
    checkout's own settings enable that the session must not load.
    """

    root: Path | None = None
    catalog: Catalog | None = None
    dropped: tuple[str, ...] = ()

    @property
    def plugins(self) -> list[str]:
        return sorted(self.catalog.revisions) if self.catalog else []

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
    directory: Path, select: Select, environment: Mapping[str, str]
) -> Selection:
    """Combine the default branch's selection with what this checkout added to it.

    The checkout's files are only read, so a branch cut before the selection changed
    still starts with the current plugins.
    """
    repo = _Repository.discover(directory, environment)
    if repo is None:
        return Selection()
    checkout = select(repo.root, directory, read_file)
    default = base = checkout
    if branch := repo.default():
        default = select(repo.root, directory, branch.read)
        parted = repo.merge_base(branch)
        base = select(repo.root, directory, parted.read) if parted else None
    catalog = Catalog.for_branch(
        repo.root, default=default, base=base, checkout=checkout
    )
    own = checkout.revisions.keys() if checkout else set()
    loaded = catalog.revisions.keys() if catalog else set()
    return Selection(repo.root, catalog, tuple(sorted(own - loaded)))


@dataclass(frozen=True, slots=True)
class Worktrees:
    """The worktrees of one repository, the main one first."""

    roots: tuple[Path, ...]

    @classmethod
    def of(cls, directory: Path, environment: Mapping[str, str]) -> Self:
        repo = _Repository.discover(directory, environment)
        if repo is None:
            return cls(())
        records = repo.git("worktree", "list", "--porcelain", "-z").split(b"\0")
        return cls(
            tuple(
                Path(os.fsdecode(record.removeprefix(b"worktree "))).resolve()
                for record in records
                if record.startswith(b"worktree ")
            )
        )

    def holds(self, directory: Path) -> bool:
        """Whether an existing directory belongs to one of these worktrees.

        A repository nested inside a worktree is a different repository.
        """
        resolved = directory.resolve()
        if not resolved.is_dir():
            return False
        root = next(
            (
                path
                for path in (resolved, *resolved.parents)
                if (path / ".git").exists()
            ),
            None,
        )
        return root in self.roots
