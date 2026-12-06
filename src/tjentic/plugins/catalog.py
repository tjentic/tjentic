from __future__ import annotations

import json
import re
import subprocess
from collections.abc import Callable, Mapping
from dataclasses import dataclass, field, replace
from pathlib import Path, PurePosixPath
from typing import Self

from tjentic.errors import TjenticError
from tjentic.git_environment import without_git_location
from tjentic.plugins.replaced import is_replaced
from tjentic.plugins.tree import PackageTree

type ReadFile = Callable[[Path], bytes | None]


def read_file(path: Path) -> bytes | None:
    try:
        return path.read_bytes()
    except FileNotFoundError:
        return None


@dataclass(frozen=True, slots=True)
class Marketplace:
    source: str
    ref: str | None = None
    local: bool = False

    def __post_init__(self) -> None:
        if not isinstance(self.source, str) or not self.source.strip():
            raise ValueError("expected a marketplace source")
        if self.ref is not None and (not isinstance(self.ref, str) or not self.ref):
            raise ValueError("expected a Git ref")

    def checkout_revision(
        self, name: str, checkout: Path, project: Path, environment: Mapping[str, str]
    ) -> str:
        if self.local:
            if checkout.resolve() != (project / self.source).resolve():
                raise TjenticError(
                    f"Native marketplace {name} uses a different directory."
                )
        else:
            origin = _git(
                checkout, environment, "config", "--local", "--get", "remote.origin.url"
            )
            if _source_url(origin) != _source_url(self.source):
                raise TjenticError(
                    f"The native checkout for {name} uses a different Git source. "
                    "Run tj plugins update here."
                )
        head = _git(checkout, environment, "rev-parse", "--verify", "HEAD")
        if self.ref:
            if re.fullmatch(r"[0-9a-fA-F]{40}", self.ref):
                matching = [self.ref.lower()]
            else:
                refs = (
                    [self.ref]
                    if self.ref.startswith("refs/")
                    else [
                        f"refs/heads/{self.ref}",
                        f"refs/remotes/origin/{self.ref}",
                        f"refs/tags/{self.ref}",
                    ]
                )
                found = _git(
                    checkout,
                    environment,
                    "for-each-ref",
                    "--format=%(refname) %(objectname) %(*objectname)",
                    "--",
                    *refs,
                )
                matching = []
                for line in found.splitlines():
                    reference, *oids = line.split()
                    if reference in refs:
                        matching.extend(oids)
            if head not in matching:
                raise TjenticError(
                    f"Marketplace {name} needs {self.ref}, found {head}. "
                    "Run tj plugins update here."
                )
        return head


@dataclass(frozen=True, slots=True)
class Settings:
    """What a host's settings in one revision of a project enable and declare."""

    plugins: frozenset[str] = frozenset()
    marketplaces: Mapping[str, Marketplace] = field(default_factory=dict)

    @property
    def used_marketplaces(self) -> set[str]:
        return {identity.partition("@")[2] for identity in self.plugins}


@dataclass(frozen=True, slots=True)
class PackageSource:
    location: str | Path
    subdirectory: str
    ref: str | None = None


@dataclass(frozen=True, slots=True)
class _Manifest:
    path: Path
    name: str
    entries: dict[str, object]

    @classmethod
    def parse(cls, path: Path, contents: bytes) -> _Manifest:
        try:
            data = json.loads(contents.decode("utf-8-sig"))
            name = data["name"]
            if not isinstance(name, str) or not isinstance(data["plugins"], list):
                raise ValueError("expected a marketplace name and plugin list")
            entries: dict[str, object] = {}
            for plugin in data["plugins"]:
                identity = f"{plugin['name']}@{name}"
                if identity in entries:
                    raise ValueError(f"duplicate marketplace entry for {identity}")
                entries[identity] = plugin["source"]
        except (KeyError, TypeError, ValueError) as error:
            raise TjenticError(f"Invalid {path}: {error}") from error
        return cls(path, name, entries)

    def package_source(self, identity: str, checkout: Path) -> PackageSource | None:
        source = self.entries[identity]
        location: str | Path = checkout
        ref = None
        if isinstance(source, str):
            subdirectory = source
        elif isinstance(source, dict):
            kind = source.get("source")
            if kind == "github":
                repo = source.get("repo")
                if not isinstance(repo, str) or "/" not in repo:
                    raise TjenticError(f"Expected a GitHub repository for {identity}.")
                location = f"https://github.com/{repo.removesuffix('.git')}.git"
            elif kind in ("git", "url", "git-subdir"):
                url = source.get("url")
                if not isinstance(url, str) or not url:
                    raise TjenticError(f"Expected a Git source URL for {identity}.")
                if kind == "git-subdir" and re.fullmatch(r"[\w.-]+/[\w.-]+", url):
                    url = f"https://github.com/{url.removesuffix('.git')}.git"
                location = url
            elif kind != "local":
                return None
            ref = source.get("ref")
            if ref is not None and (not isinstance(ref, str) or not ref):
                raise TjenticError(f"Expected a Git ref for {identity} in {self.path}.")
            subdirectory = source.get("path", "")
        else:
            return None
        if not isinstance(subdirectory, str):
            raise TjenticError(
                f"Expected a publisher-relative plugin path for {identity}."
            )
        path = PurePosixPath(subdirectory)
        if path.is_absolute() or ".." in path.parts or "\\" in subdirectory:
            raise TjenticError(
                f"Expected a publisher-relative plugin path for {identity}."
            )
        return PackageSource(location, path.as_posix() if path.parts else "", ref)

    def revision(self, identity: str, head: str | None = None) -> str | None:
        if identity not in self.entries:
            raise TjenticError(
                f"Missing native marketplace entry for {identity} in {self.path}."
            )
        source = self.entries[identity]
        if isinstance(source, str) or (
            isinstance(source, dict) and source.get("source") == "local"
        ):
            return head
        if not isinstance(source, dict):
            raise TjenticError(
                f"Unsupported plugin source for {identity} in {self.path}."
            )
        pin = source.get("sha")
        if pin is not None:
            if not isinstance(pin, str) or not re.fullmatch(r"[0-9a-fA-F]{40}", pin):
                raise TjenticError(
                    f"{identity} needs an exact Git commit in {self.path}."
                )
            return pin.lower()
        ref = source.get("ref")
        if isinstance(ref, str) and re.fullmatch(r"[0-9a-fA-F]{40}", ref):
            return ref.lower()
        if source.get("source") not in ("url", "git", "github", "git-subdir"):
            raise TjenticError(
                f"Select a Git-backed source for {identity} in {self.path}."
            )
        return None


@dataclass(frozen=True, slots=True)
class Catalog:
    """The plugins a project enables, and the pins their marketplaces publish.

    A project names plugins only. `resolved` reads each marketplace's pins from the
    checkout the host holds, so nothing here records a commit.
    """

    root: Path
    revisions: dict[str, str | None]
    marketplaces: dict[str, Marketplace | None]
    manifests: dict[str, Path]
    sources: dict[str, PackageSource]
    trees: dict[str, PackageTree]

    @classmethod
    def project(
        cls,
        root: Path,
        enabled: set[str],
        publishers: dict[str, Marketplace],
    ) -> Self | None:
        if not enabled:
            return None
        revisions: dict[str, str | None] = {}
        markets: dict[str, Marketplace | None] = {}
        for identity in sorted(enabled):
            plugin_name, separator, market = identity.partition("@")
            if not separator or not plugin_name or not market or "@" in market:
                raise TjenticError(f"Expected a native plugin@marketplace: {identity}.")
            # An enabled ID can refer to a marketplace already known to this host.
            markets[market] = publishers.get(market)
            revisions[identity] = None
        return cls(root, revisions, markets, {}, {}, {})

    @classmethod
    def for_branch(
        cls,
        root: Path,
        *,
        default: Settings,
        base: Settings | None,
        checkout: Settings,
        main_worktree: Path,
        personal: frozenset[str] = frozenset(),
    ) -> Self | None:
        """Select the default branch's plugins and the ones this checkout added.

        `base` is what the checkout selected where the two branches parted, or `None`
        when that cannot be known. A plugin or marketplace declaration the checkout
        removed stays until that is merged, and a replaced marketplace is never
        selected. With no `base`, the checkout's declaration applies only to a
        marketplace it takes a plugin from that the default branch does not. A
        relative local marketplace the checkout lacks is read from the main worktree.
        `personal` names more plugins, whose marketplace no branch can redirect: one
        the project also takes a plugin from comes from the default branch's
        declaration, and one only they use from the host's own registration.
        """
        added = checkout.plugins - (base.plugins if base else frozenset())
        enabled = {
            identity
            for identity in default.plugins | added
            if not is_replaced(identity)
        }
        project_markets = Settings(frozenset(enabled)).used_marketplaces
        personal_markets = Settings(personal).used_marketplaces
        enabled |= personal
        own_markets = Settings(added - default.plugins).used_marketplaces
        publishers = {}
        for name in {identity.partition("@")[2] for identity in enabled}:
            mine = checkout.marketplaces.get(name)
            theirs = default.marketplaces.get(name)
            if name in personal_markets:
                if theirs and name in project_markets:
                    publishers[name] = _from_main_worktree(theirs, mine, main_worktree)
                continue
            changed = (
                mine != base.marketplaces.get(name) if base else name in own_markets
            )
            unknown = theirs is None and name not in default.used_marketplaces
            if mine and (changed or unknown):
                publishers[name] = mine
            elif theirs:
                publishers[name] = _from_main_worktree(theirs, mine, main_worktree)
        return cls.project(root, enabled, publishers)

    def resolved(
        self, manifests: Mapping[str, Path], environment: Mapping[str, str]
    ) -> Catalog:
        """Verify the native Git snapshot of each marketplace and read its pins."""
        revisions = self.revisions.copy()
        trees = {}
        sources = {}
        for name, publisher in self.marketplaces.items():
            manifest = manifests.get(name)
            if manifest is None or not manifest.is_file():
                repair = (
                    "Run tj plugins update here."
                    if publisher
                    else "Add it to the client first: TJ adds only a marketplace "
                    "the project declares."
                )
                raise TjenticError(f"Missing marketplace {name}. {repair}")
            checkout = manifest.parents[1]
            if manifest.parent.name == "plugins":
                checkout = manifest.parents[2]
            head = (
                publisher.checkout_revision(name, checkout, self.root, environment)
                if publisher
                else _git(checkout, environment, "rev-parse", "--verify", "HEAD")
            )
            _git(
                checkout,
                environment,
                "ls-files",
                "--error-unmatch",
                "--",
                str(manifest),
            )
            _git(
                checkout,
                environment,
                "diff",
                "--no-ext-diff",
                "--quiet",
                "HEAD",
                "--",
                str(manifest),
            )
            contents = read_file(manifest)
            if contents is None:
                raise TjenticError(f"Missing native marketplace {name} at {manifest}.")
            published = _Manifest.parse(manifest, contents)
            if published.name != name:
                raise TjenticError(f"Expected native marketplace {name} at {manifest}.")
            for identity in revisions:
                if identity.partition("@")[2] == name:
                    revisions[identity] = published.revision(identity, head)
                    if source := published.package_source(identity, checkout):
                        sources[identity] = source
                        if isinstance(source.location, Path) and source.subdirectory:
                            trees[identity] = PackageTree.read(
                                source.location, head, source.subdirectory, environment
                            )
        return replace(
            self,
            revisions=revisions,
            manifests=dict(manifests),
            sources=sources,
            trees=trees,
        )

    def package_source(self, identity: str) -> PackageSource | None:
        return self.sources.get(identity)

    def check_legacy(self, directory: Path) -> None:
        """Detect the old updater's instructions so the same rules cannot load twice."""
        current = directory.resolve()
        while current.is_relative_to(self.root):
            for name in ("AGENTS.md", "AGENTS.override.md", "CLAUDE.md"):
                path = current / name
                if (
                    path.is_file()
                    and b"<!-- tjentic:standards:start -->" in path.read_bytes()
                ):
                    raise TjenticError(
                        f"Remove the marked standards block from {path}. "
                        "The selected plugins deliver these rules at SessionStart."
                    )
            if current == self.root:
                break
            current = current.parent


def _from_main_worktree(
    theirs: Marketplace, mine: Marketplace | None, main_worktree: Path
) -> Marketplace:
    """A relative local marketplace the checkout lacks is read from the main
    worktree."""
    if theirs.local and mine != theirs:
        return replace(theirs, source=str((main_worktree / theirs.source).resolve()))
    return theirs


def _source_url(url: str) -> str:
    for prefix in ("https://github.com/", "git@github.com:", "ssh://git@github.com/"):
        if url.startswith(prefix):
            return "https://github.com/" + url.removeprefix(prefix).removesuffix(".git")
    return url


def _git(directory: Path, environment: Mapping[str, str], *args: str) -> str:
    result = subprocess.run(
        ["git", "--no-replace-objects", *args],
        cwd=directory,
        env={
            **without_git_location(environment),
            "GIT_NO_LAZY_FETCH": "1",
            "GIT_ALLOW_PROTOCOL": "",
        },
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    if result.returncode:
        raise TjenticError(
            f"Cannot verify the native marketplace checkout at {directory}. "
            "Run tj plugins update here."
        )
    return result.stdout.strip()
