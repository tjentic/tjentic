"""Decide which plugins a session in this checkout loads."""

from __future__ import annotations

import logging
import os
import subprocess
import tomllib
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import Self

from tjentic.errors import TjenticError
from tjentic.git_environment import without_git_location
from tjentic.plugins.catalog import Catalog, ReadFile, Settings, read_file
from tjentic.plugins.replaced import is_replaced

type ReadSettings = Callable[[Path, Path, ReadFile], Settings]

_log = logging.getLogger(__name__)


@dataclass(frozen=True, slots=True)
class _Repository:
    root: Path
    environment: Mapping[str, str]

    @classmethod
    def discover(cls, directory: Path, environment: Mapping[str, str]) -> Self | None:
        environment = without_git_location(environment)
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

    def names_a_ref(self, name: str) -> bool:
        result = subprocess.run(
            ["git", "check-ref-format", name],
            cwd=self.root,
            env=self.environment,
            capture_output=True,
            check=False,
        )
        return not result.returncode

    def personal(self) -> frozenset[str]:
        """The plugins named by the clone's personal layer, `plugins` in
        `tjentic/config.toml` in its Git folder, which every worktree shares and Git
        never commits. Its other keys belong to other features."""
        common = self.git("rev-parse", "--path-format=absolute", "--git-common-dir")
        path = Path(os.fsdecode(common).rstrip("\r\n")) / "tjentic" / "config.toml"
        for part in (path.parent, path):
            if part.is_symlink() and not part.exists():
                raise TjenticError(f"Invalid {path}: {part} links to nothing.")
        # Windows reports a path through a file as missing.
        if path.parent.exists() and not path.parent.is_dir():
            raise TjenticError(f"Invalid {path}: expected a folder at {path.parent}.")
        try:
            contents = read_file(path)
        except OSError as error:
            raise TjenticError(f"Invalid {path}: {error}") from error
        if contents is None:
            return frozenset()
        try:
            data = tomllib.loads(contents.decode("utf-8-sig"))
        except ValueError as error:
            raise TjenticError(f"Invalid {path}: {error}") from error
        plugins = data.get("plugins", [])
        if not isinstance(plugins, list) or not all(map(_qualified, plugins)):
            raise TjenticError(
                f"Invalid {path}: expected plugins to be a list of plugin@marketplace."
            )
        if replaced := sorted(filter(is_replaced, plugins)):
            raise TjenticError(
                f"{path} names {', '.join(replaced)}, from a replaced marketplace. "
                "Name the plugin from the tjentic marketplace instead."
            )
        return frozenset(plugins)

    def main_worktree(self) -> Path:
        """The repository's main checkout, or this one when it has none."""
        record = self.git("worktree", "list", "--porcelain", "-z").partition(b"\0")[0]
        main = Path(os.fsdecode(record.removeprefix(b"worktree "))).resolve()
        return main if (main / ".git").exists() else self.root

    def default(self) -> _Snapshot | None:
        """Read the branch a remote's `HEAD` names, `origin`'s where several do."""
        heads = {}
        for remote in ("origin", *os.fsdecode(self.git("remote")).splitlines()):
            head = f"refs/remotes/{remote}/HEAD"
            # A partial fetch records a remote named by its URL or path: not a ref.
            if self.names_a_ref(head) and (
                target := self.git(
                    "symbolic-ref", "--quiet", head, missing=True
                ).strip()
            ):
                heads[remote] = os.fsdecode(target)
        if "origin" in heads or len(heads) == 1:
            remote = "origin" if "origin" in heads else next(iter(heads))
            ref = heads[remote]
            published = self.git(
                "rev-parse", "--verify", "--quiet", f"{ref}^{{commit}}", missing=True
            ).strip()
            if not published:
                raise TjenticError(
                    f"{remote}/HEAD in {self.root} names a branch that is gone. Run "
                    f"git fetch {remote}, then git remote set-head {remote} --auto."
                )
            # The local default branch may contain an adoption commit not pushed yet.
            local = "refs/heads/" + ref.removeprefix(f"refs/remotes/{remote}/")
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
                published.decode("ascii"),
                "--not",
                commit.decode("ascii"),
            ):
                return _Snapshot(self, local, commit.decode("ascii"))
            return _Snapshot(self, ref, published.decode("ascii"))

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


def _qualified(identity: object) -> bool:
    if not isinstance(identity, str):
        return False
    name, separator, marketplace = identity.partition("@")
    return bool(name and separator and marketplace) and "@" not in marketplace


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
    ones it loads that those settings lack. `redeclared` names the marketplaces it
    loads from that are declared differently there, and `undeclared` those it takes
    from the host though the checkout declares them. `personal` names the plugins only
    the clone's personal layer selects.
    """

    root: Path | None = None
    catalog: Catalog | None = None
    dropped: tuple[str, ...] = ()
    added: tuple[str, ...] = ()
    redeclared: tuple[str, ...] = ()
    undeclared: tuple[str, ...] = ()
    personal: tuple[str, ...] = ()

    @property
    def plugins(self) -> list[str]:
        return sorted(self.catalog.revisions) if self.catalog else []

    @property
    def committed(self) -> list[str]:
        """The plugins the project selects, without the clone's personal ones."""
        return [identity for identity in self.plugins if identity not in self.personal]

    @property
    def checkout_edits(self) -> list[str]:
        """What to change so the checkout's own settings load exactly this."""
        edits = []
        if self.added:
            edits.append(f"enable {', '.join(self.added)}")
        if self.dropped:
            edits.append(f"disable {', '.join(self.dropped)}")
        if self.redeclared:
            markets = ", ".join(self.redeclared)
            edits.append(f"declare {markets} as the default branch does")
        if self.undeclared:
            markets = ", ".join(self.undeclared)
            edits.append(f"remove the declaration of {markets}")
        return edits

    def require_native(self) -> None:
        """Refuse a checkout that still selects its standards as Markdown files."""
        if (
            not self.committed
            and self.root
            and (self.root / ".tjentic" / "standards.toml").is_file()
        ):
            raise TjenticError(
                "This checkout selects Markdown files in .tjentic/standards.toml. "
                "Migrate to native SessionStart plugins before continuing."
            )


def session_selection(
    directory: Path,
    read_settings: ReadSettings,
    environment: Mapping[str, str],
    *,
    personal: bool = False,
) -> Selection:
    """Combine the default branch's selection with what this checkout added to it,
    and with the clone's personal layer when `personal` is set.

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
    chosen = repo.personal() if personal else frozenset()
    catalog = Catalog.for_branch(
        repo.root,
        default=default,
        base=base,
        checkout=checkout,
        main_worktree=repo.main_worktree(),
        personal=chosen,
    )
    loaded = frozenset(catalog.revisions if catalog else ())
    publishers = catalog.marketplaces if catalog else {}
    differing = {
        name: publisher
        for name, publisher in sorted(publishers.items())
        if checkout.marketplaces.get(name) != publisher
    }
    return Selection(
        repo.root,
        catalog,
        tuple(sorted(checkout.plugins - loaded)),
        tuple(sorted(loaded - checkout.plugins)),
        tuple(name for name, publisher in differing.items() if publisher),
        tuple(name for name, publisher in differing.items() if not publisher),
        tuple(sorted(chosen - default.plugins - checkout.plugins)),
    )


def personal_plugins(directory: Path, environment: Mapping[str, str]) -> frozenset[str]:
    """The plugins the personal layer of the clone holding `directory` names."""
    repo = _Repository.discover(directory, environment)
    return repo.personal() if repo else frozenset()


def checkout_roots(directory: Path, environment: Mapping[str, str]) -> tuple[Path, ...]:
    """The root of this checkout, then of its repository's main worktree."""
    repo = _Repository.discover(directory, environment)
    return (repo.root, repo.main_worktree()) if repo else ()
