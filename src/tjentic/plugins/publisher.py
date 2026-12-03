"""Read the selected publisher tree that proves a host's Git-less plugin copy."""

import hashlib
import re
import subprocess
from collections.abc import Mapping
from pathlib import Path

from tjentic.git_environment import without_git_location
from tjentic.hosts.host import Host
from tjentic.plugins.catalog import Catalog, PackageSource
from tjentic.plugins.tree import PackageTree, TreeError


def published_head(
    identity: str, source: PackageSource, environment: Mapping[str, str]
) -> str:
    """The commit that a plugin source without a pin points at now."""
    ref = source.ref or "HEAD"
    names = (
        [ref]
        if ref == "HEAD" or ref.startswith("refs/")
        else [f"refs/heads/{ref}", f"refs/tags/{ref}"]
    )
    patterns = [*names, *(f"{name}^{{}}" for name in names)]
    failure = f"Cannot read the current commit of {identity} from its publisher."
    try:
        result = subprocess.run(
            ["git", "ls-remote", "--", str(source.location), *patterns],
            env={**without_git_location(environment), "GIT_TERMINAL_PROMPT": "0"},
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            check=False,
            timeout=90,
        )
    except (OSError, subprocess.TimeoutExpired) as error:
        raise TreeError(failure) from error
    if result.returncode:
        raise TreeError(f"{failure} {result.stderr.strip()}")
    found = dict(line.split("\t")[::-1] for line in result.stdout.splitlines())
    for name in names:
        # An annotated tag lists its commit under the peeled name.
        if commit := found.get(f"{name}^{{}}") or found.get(name):
            return commit
    raise TreeError(f"{failure} It has no ref {ref}.")


def published_tree(
    host: Host,
    catalog: Catalog,
    identity: str,
    revision: str,
    environment: Mapping[str, str],
    *,
    acquire: bool,
) -> PackageTree:
    if not re.fullmatch(r"[0-9a-fA-F]{40}", revision):
        raise TreeError(f"Invalid recorded Git revision for {identity}.")
    if identity in catalog.trees:
        return catalog.trees[identity]
    source = catalog.package_source(identity)
    if source is None:
        raise TreeError(f"Missing selected Git source for {identity}.")
    if isinstance(source.location, Path):
        return PackageTree.read(
            source.location, revision, source.subdirectory, environment
        )

    ref = source.ref if catalog.revisions[identity] is None else None
    namespace = f"{source.location}\0{ref}" if ref else source.location
    key = hashlib.sha256(namespace.encode("utf-8")).hexdigest()
    store = host.profile(environment) / "tjentic" / "publisher-trees" / key
    proof = f"refs/tjentic/{revision}"

    def verified_tree() -> PackageTree:
        if ref:
            target = subprocess.run(
                [
                    "git",
                    "-c",
                    "core.longpaths=true",
                    "--no-replace-objects",
                    "rev-parse",
                    "--verify",
                    f"{proof}^{{commit}}",
                ],
                cwd=store,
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
            if target.returncode or target.stdout.strip() != revision:
                raise TreeError(
                    f"{identity} at {revision} does not match publisher ref {ref}."
                )
        return PackageTree.read(store, revision, source.subdirectory, environment)

    if (store / "HEAD").is_file():
        try:
            return verified_tree()
        except TreeError:
            pass  # Setup can reacquire an incomplete object store.
    if not acquire:
        raise TreeError(
            f"Missing publisher tree for {identity} at {revision}. "
            f"Run tj plugins update --host {host}."
        )
    # Keep immutable commit and tree objects. Installed command and rule bodies
    # are read by the host from its native cache. Checks stay offline.
    store.mkdir(parents=True, exist_ok=True)
    for args in (
        ["init", "--bare", "--quiet"],
        [
            "fetch",
            "--quiet",
            "--no-tags",
            "--depth=1",
            "--filter=blob:none",
            "--",
            source.location,
            f"+{ref or revision}:{proof}",
        ],
    ):
        try:
            result = subprocess.run(
                ["git", "-c", "core.longpaths=true", "--no-replace-objects", *args],
                cwd=store,
                env={
                    **without_git_location(environment),
                    "GIT_TERMINAL_PROMPT": "0",
                },
                capture_output=True,
                check=False,
                timeout=90,
            )
        except (OSError, subprocess.TimeoutExpired) as error:
            raise TreeError(
                f"Git could not acquire the publisher tree for {identity}."
            ) from error
        if result.returncode:
            raise TreeError(
                f"Cannot acquire the selected Git tree for {identity} at {revision}."
            )
    return verified_tree()
