"""Provision the contributor plugins selected by the current Git worktree."""

from __future__ import annotations

import argparse
import sys
from collections.abc import Mapping, Sequence
from itertools import chain
from pathlib import Path
from typing import Protocol

from tjentic.errors import TjenticError
from tjentic.hosts.claude import plugins as claude
from tjentic.hosts.codex import plugins as codex
from tjentic.hosts.host import Host
from tjentic.locking import exclusive
from tjentic.plugins.catalog import Catalog, ReadFile, Settings, read_file
from tjentic.plugins.conventions import Conventions
from tjentic.plugins.startup import Installation
from tjentic.plugins.worktree import personal_plugins, session_selection


class _Adapter(Protocol):
    def settings(
        self, root: Path, directory: Path, read: ReadFile = read_file
    ) -> Settings: ...

    def resolve(
        self,
        catalog: Catalog,
        directory: Path,
        environment: Mapping[str, str],
        *,
        refresh: bool,
    ) -> Catalog: ...

    def retire_replaced(self, root: Path, environment: Mapping[str, str]) -> None: ...

    def update(
        self,
        catalog: Catalog,
        directory: Path,
        plugins: list[str],
        environment: Mapping[str, str],
    ) -> None: ...

    def check_startup(
        self,
        catalog: Catalog,
        directory: Path,
        plugins: Sequence[str],
        environment: Mapping[str, str],
    ) -> Mapping[str, Installation]: ...

    HOST: Host


_NATIVE: tuple[_Adapter, ...] = (claude, codex)
_ADAPTERS = {adapter.HOST: adapter for adapter in _NATIVE}


def add_command(commands: argparse._SubParsersAction[argparse.ArgumentParser]) -> None:
    plugins = commands.add_parser("plugins", help="manage native contributor plugins")
    actions = plugins.add_subparsers(dest="plugins_action", required=True)
    update = actions.add_parser("update", help="install the selected plugin revisions")
    update.add_argument(
        "--dry-run", action="store_true", help="show what this checkout selects"
    )
    check = actions.add_parser(
        "check", help="check selected startup hooks before working"
    )
    for action in (update, check):
        action.add_argument(
            "--host",
            type=Host,
            choices=list(Host),
            help="select a host (required outside a session)",
        )


def verify(host: Host, directory: Path, environment: Mapping[str, str]) -> None:
    """Guard managed launches while leaving projects without a selection alone."""
    verified(host, directory, environment)


def verified(
    host: Host,
    directory: Path,
    environment: Mapping[str, str],
    *,
    personal: bool = False,
) -> Mapping[str, Installation]:
    """The install of each plugin a session in `directory` loads, checked as at launch,
    with the clone's personal plugins when `personal` is set.

    A project without a selection has none.
    """
    adapter = _ADAPTERS[host]
    selection = session_selection(
        directory, adapter.settings, environment, personal=personal
    )
    selection.require_native()
    if catalog := selection.catalog:
        if selection.committed:
            catalog.check_legacy(directory)
        catalog = adapter.resolve(
            catalog, directory.resolve(), environment, refresh=False
        )
        return adapter.check_startup(
            catalog, directory.resolve(), selection.plugins, environment
        )
    return {}


def conventions(
    host: Host, directory: Path, environment: Mapping[str, str]
) -> Conventions:
    """The conventions of each plugin selected for `directory`, read from the installs
    `verified` checks. A plugin loaded only as another's dependency adds none.

    A Claude session also takes those of the clone's personal plugins, which Claude
    loads from its local settings. Codex has no way to load a plugin for one clone.
    """
    personal = host is Host.CLAUDE
    return _collect(verified(host, directory, environment, personal=personal))


def codex_gap(directory: Path, environment: Mapping[str, str]) -> str | None:
    """What to tell a Codex user about the clone's personal plugins, if it has any.

    Codex never reads the personal layer, so one TJ can't read gives no notice
    rather than stopping a Codex session."""
    try:
        plugins = personal_plugins(directory, environment)
    except TjenticError:
        return None
    if plugins:
        return (
            f"Codex doesn't load the plugins this clone selects personally "
            f"({', '.join(sorted(plugins))}): it has no setting for one clone."
        )
    return None


def _collect(installs: Mapping[str, Installation]) -> Conventions:
    return Conventions.collect(
        chain.from_iterable(
            install.conventions(identity.partition("@")[0])
            for identity, install in installs.items()
        )
    )


def run(
    args: argparse.Namespace, directory: Path, environment: Mapping[str, str]
) -> None:
    host = args.host or Host.current(environment)
    if host is None:
        raise TjenticError(
            "Outside a host session, pass --host codex or --host claude."
        )
    adapter = _ADAPTERS[host]
    # As `conventions` reads it, so a check refuses what a launch would.
    selection = session_selection(
        directory, adapter.settings, environment, personal=host is Host.CLAUDE
    )
    if host is Host.CODEX and (gap := codex_gap(directory, environment)):
        print(gap, file=sys.stderr, flush=True)
    selection.require_native()
    catalog, plugins = selection.catalog, selection.plugins
    if catalog is None:
        raise TjenticError(f"No {host} contributor plugins selected in this checkout.")
    if selection.committed:
        catalog.check_legacy(directory)
    if args.plugins_action == "update":
        if args.dry_run:
            for identity in plugins:
                print(f"{identity} from marketplace {identity.partition('@')[2]}")
            return
        profile = host.profile(environment)
        profile.mkdir(parents=True, exist_ok=True)
        with exclusive(profile / "tj-plugin-update.lock"):
            adapter.retire_replaced(catalog.root, environment)
            catalog = adapter.resolve(
                catalog, directory.resolve(), environment, refresh=True
            )
            for identity in plugins:
                print(
                    f"{identity} {catalog.revisions[identity] or 'publisher revision'}",
                    flush=True,
                )
            adapter.update(catalog, directory.resolve(), plugins, environment)
        option = f" --host {host}" if args.host else ""
        print(f"Run tj plugins check{option} before starting a new session.")
    else:
        catalog = adapter.resolve(
            catalog, directory.resolve(), environment, refresh=False
        )
        installs = adapter.check_startup(
            catalog, directory.resolve(), plugins, environment
        )
        if host is Host.CLAUDE:
            # A launch also puts these together, and can refuse them.
            _collect(installs)
        print(f"Verified {len(plugins)} {host} contributor plugins for {directory}.")
