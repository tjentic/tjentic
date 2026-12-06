import json
import os
import stat
import subprocess
import sys
from collections.abc import Iterator, Mapping, Sequence
from contextlib import contextmanager, suppress
from dataclasses import dataclass, field
from pathlib import Path
from typing import Self

from tjentic.errors import TjenticError
from tjentic.git_environment import without_git_location
from tjentic.hosts.host import Host
from tjentic.plugins.catalog import (
    Catalog,
    Marketplace,
    ReadFile,
    Settings,
    read_file,
)
from tjentic.plugins.publisher import published_head, published_tree
from tjentic.plugins.replaced import REPLACED_MARKETPLACES, is_replaced
from tjentic.plugins.startup import (
    Installation,
    StartupError,
    as_object,
    as_rows,
    native_matcher,
    read_object,
    require_commands,
    require_revision,
)
from tjentic.plugins.tree import TreeError

HOST = Host.CLAUDE
_REMOVABLE_SCOPES = ("user", "project", "local")


def settings(root: Path, directory: Path, read: ReadFile = read_file) -> Settings:
    path = root / ".claude" / "settings.json"
    contents = read(path)
    try:
        data = json.loads(contents.decode("utf-8-sig")) if contents else {}
        plugins = data.get("enabledPlugins", {})
        if not isinstance(plugins, dict):
            raise ValueError("expected an enabledPlugins table")
        active = frozenset(key for key, enabled in plugins.items() if enabled is True)
        used = {key.partition("@")[2] for key in active}
        markets = {}
        for name, declaration in data.get("extraKnownMarketplaces", {}).items():
            try:
                markets[name] = _marketplace(name, declaration)
            except (AttributeError, KeyError, TypeError, ValueError):
                # Only a declaration this file selects from has to be usable.
                if name in used:
                    raise
    except (AttributeError, KeyError, TypeError, ValueError) as error:
        raise TjenticError(f"Invalid {path}: {error}") from error
    return Settings(active, markets)


def _marketplace(name: str, declaration: dict[str, dict[str, str]]) -> Marketplace:
    source = declaration["source"]
    kind = source["source"]
    if kind == "github":
        url = f"https://github.com/{source['repo']}.git"
    elif kind == "git":
        url = source["url"]
    elif kind == "directory":
        url = source["path"]
    else:
        raise ValueError(f"unsupported marketplace source {kind} for {name}")
    return Marketplace(url, source.get("ref"), local=kind == "directory")


def _plugin_command(
    directory: Path, environment: Mapping[str, str], *args: str
) -> None:
    result = subprocess.run(
        [*HOST.command(), "plugin", *args, "--json"],
        cwd=directory,
        env=environment,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    if result.returncode:
        raise TjenticError(
            f"Claude plugin command failed: {' '.join(args)}. {result.stderr.strip()}"
        )


@contextmanager
def _project_directory(project: Path) -> Iterator[Path]:
    """Claude finds a local install from the directory it runs in.

    A deleted worktree keeps its install record, so recreate the empty directory for
    as long as Claude needs it.
    """
    created = [path for path in (project, *project.parents) if not path.exists()]
    project.mkdir(parents=True, exist_ok=True)
    try:
        yield project
    finally:
        for path in created:
            with suppress(OSError):
                path.rmdir()


def retire_replaced(root: Path, environment: Mapping[str, str]) -> None:
    """Remove what the central `tjentic` marketplace replaced, at every scope.

    Claude loads the first install record it finds for a plugin, so a record left by
    a replaced marketplace would shadow the one that replaces it.
    """
    for market in _claude_rows(root, environment, ("marketplace", "list")):
        # Removing a marketplace also uninstalls its plugins from every project.
        if market.get("name") in REPLACED_MARKETPLACES:
            _plugin_command(
                root, environment, "marketplace", "remove", str(market["name"])
            )
    # An install can outlive its marketplace.
    for row in _claude_rows(root, environment):
        identity, scope = row.get("id"), row.get("scope")
        if not isinstance(identity, str) or not is_replaced(identity):
            continue
        if scope not in _REMOVABLE_SCOPES:
            continue
        project = row.get("projectPath")
        with _project_directory(
            Path(project) if isinstance(project, str) else root
        ) as where:
            _plugin_command(
                where, environment, "uninstall", identity, "--scope", str(scope)
            )


def resolve(
    catalog: Catalog, directory: Path, environment: Mapping[str, str], *, refresh: bool
) -> Catalog:
    registry = HOST.profile(environment) / "plugins" / "known_marketplaces.json"
    if refresh:
        known = read_object(registry) if registry.is_file() else {}
        for name, publisher in catalog.marketplaces.items():
            if publisher is None:
                # No project declares it, as with a personal plugin's, so TJ can only
                # refresh the copy Claude registered.
                if name in known:
                    try:
                        _plugin_command(
                            catalog.root, environment, "marketplace", "update", name
                        )
                    except TjenticError as error:
                        print(
                            f"Could not refresh marketplace {name}, so its plugins "
                            f"stay at the commit Claude has. {error}",
                            file=sys.stderr,
                            flush=True,
                        )
                continue
            source = publisher.source
            if publisher.local:
                source = str((catalog.root / source).resolve())
            elif publisher.ref:
                source = f"{source}#{publisher.ref}"
            _plugin_command(
                catalog.root,
                environment,
                "marketplace",
                "add",
                source,
                "--scope",
                "local",
            )
            if not publisher.local:
                _plugin_command(
                    catalog.root, environment, "marketplace", "update", name
                )
    known = read_object(registry) if registry.is_file() else {}
    manifests = {}
    for name in catalog.marketplaces:
        entry = known.get(name)
        if isinstance(entry, dict) and isinstance(
            path := entry.get("installLocation"), str
        ):
            manifests[name] = Path(path) / ".claude-plugin/marketplace.json"
    return catalog.resolved(manifests, environment)


def update(
    catalog: Catalog,
    directory: Path,
    plugins: list[str],
    environment: Mapping[str, str],
) -> None:
    repository = _Repository.of(directory, environment)

    def records(identity: str) -> list[dict[str, object]]:
        return _repository_records(
            _claude_rows(directory, environment), identity, repository
        )

    def enabled(identity: str) -> bool:
        found = records(identity)
        return bool(found) and found[0].get("enabled") is True

    def ready(identity: str) -> bool:
        if not enabled(identity):
            return False
        try:
            installed = installation(directory, identity, environment)
        except ReceiptError:
            return False  # A reinstall or update records it.
        if installed is None:
            return False
        commit = catalog.revisions[identity]
        source = catalog.package_source(identity)
        if commit is None and source and isinstance(source.location, str):
            # Read each time: the publisher can move while Claude installs.
            commit = published_head(identity, source, environment)
        if commit and installed.revision != commit:
            return False
        tree = published_tree(
            HOST, catalog, identity, installed.revision, environment, acquire=True
        )
        try:
            tree.verify(installed.root, native_metadata=_lease, acquire=True)
        except TreeError:
            return False
        return True

    def invoke(where: Path, *args: str) -> None:
        _plugin_command(where, environment, *args)

    def reinstall(identity: str, places: list[Path]) -> None:
        restore = f"`claude plugin install {identity} --scope local`"
        # Said first, so a run that stops partway has already told how to recover.
        print(
            f"Reinstalling {identity}. If this stops, run {restore} in each of: "
            f"{', '.join(map(str, places))}",
            file=sys.stderr,
            flush=True,
        )
        problems: list[str] = []

        def report(problem: str) -> None:
            problems.append(problem)
            # At once too, so an interrupt can't drop it. A closed terminal must
            # not stop the copies being restored.
            with suppress(OSError, ValueError):
                print(problem, file=sys.stderr, flush=True)

        try:
            for place in places:
                invoke(place, "uninstall", identity, "--scope", "local", "--keep-data")
        except (OSError, TjenticError) as error:
            report(f"{str(error).rstrip('.')}.")
        finally:
            # In the order Claude listed them. Installing a copy that is still there
            # changes nothing, so this also covers a removal that stopped midway.
            for place in places:
                try:
                    invoke(place, "install", identity, "--scope", "local")
                except (OSError, TjenticError) as error:
                    report(
                        f"If {place} lacks the plugin, run {restore} there ({error})."
                    )
        if problems:
            raise TjenticError(" ".join(problems))

    def bring_current(identity: str) -> None:
        if ready(identity):
            return
        if not enabled(identity):
            invoke(catalog.root, "install", identity, "--scope", "local")
        if not ready(identity) and (found := records(identity)):
            # Claude updates the copy it loads, whichever worktree installed it.
            loaded = found[0]
            where = Path(str(loaded.get("projectPath") or catalog.root))
            invoke(where, "update", identity, "--scope", str(loaded["scope"]))
        if not ready(identity):
            found = records(identity)
            local = [record for record in found if record["scope"] == "local"]
            # A reinstalled copy is listed last, behind any shared install.
            if local and len(local) == len(found):
                # A registration keeps its commit through a damaged cache or an
                # unchanged version. Replace every local copy where it was,
                # retaining the plugin's user data.
                places = [Path(str(record["projectPath"])) for record in local]
                reinstall(identity, places)
        if not ready(identity):
            raise TjenticError(_unrepaired(identity, records(identity)))

    failures = []
    for identity in plugins:
        try:
            bring_current(identity)
        except (OSError, TjenticError) as error:
            failures.append(f"{identity}: {str(error).rstrip('.')}.")
    if failures:
        raise TjenticError(" ".join(failures))


def _unrepaired(identity: str, records: list[dict[str, object]]) -> str:
    message = f"Claude did not install the selected revision of {identity}."
    shared = next(
        (record for record in records if record["scope"] in ("user", "project")), None
    )
    if shared is None:
        return message
    # Removing it changes the user's settings or a worktree's tracked ones.
    scope = shared["scope"]
    where = f"In {shared['projectPath']}, run" if scope == "project" else "Run"
    return (
        f"{message} Its {scope} install is in the way, and TJ leaves that to you. "
        f"{where} `claude plugin uninstall {identity} --scope {scope} --keep-data`, "
        "then run "
        "`tj plugins update --host claude` in this checkout."
    )


def _settings_root(directory: Path, environment: Mapping[str, str]) -> Path | None:
    """The directory Claude files a checkout's repository-wide installs under.

    Linked worktrees share their main worktree, or a bare repository itself. A checkout
    whose Git directory is kept elsewhere, as a submodule's is, stands alone.
    """
    found: list[Path] = []
    for flag in ("--show-toplevel", "--git-dir", "--git-common-dir"):
        # One value per call: a path may hold a line break.
        try:
            result = subprocess.run(
                ["git", "rev-parse", "--path-format=absolute", flag],
                cwd=directory,
                env=without_git_location(environment),
                capture_output=True,
                check=False,
            )
        except OSError:
            return None  # The directory is gone or unreadable.
        if result.returncode:
            return None
        found.append(Path(os.fsdecode(result.stdout.removesuffix(b"\n"))).resolve())
    top, own, common = found
    if common.name == ".git":
        return common.parent
    return top if own == common else common


@dataclass(frozen=True, slots=True)
class _Repository:
    """The install directories Claude counts as one checkout's repository."""

    root: Path | None
    environment: Mapping[str, str]
    _held: dict[str, bool] = field(default_factory=dict)

    @classmethod
    def of(cls, directory: Path, environment: Mapping[str, str]) -> Self:
        return cls(_settings_root(directory, environment), environment)

    def holds(self, project: str) -> bool:
        if project not in self._held:
            root = _settings_root(Path(project), self.environment)
            self._held[project] = root is not None and root == self.root
        return self._held[project]


def _claude_rows(
    directory: Path, environment: Mapping[str, str], command: Sequence[str] = ("list",)
) -> list[dict[str, object]]:
    try:
        result = subprocess.run(
            [*Host.CLAUDE.command(), "plugin", *command, "--json"],
            cwd=directory,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            check=False,
            timeout=30,
            env=environment,
        )
    except subprocess.TimeoutExpired as error:
        raise StartupError(
            f"Claude plugin {' '.join(command)} timed out in {directory}."
        ) from error
    if result.returncode:
        raise StartupError(
            f"Claude could not run plugin {' '.join(command)} in {directory}."
        )
    try:
        return as_rows(json.loads(result.stdout))
    except ValueError as error:
        raise StartupError(
            f"Invalid Claude plugin {' '.join(command)} output."
        ) from error


def _repository_records(
    rows: list[dict[str, object]], identity: str, repository: _Repository
) -> list[dict[str, object]]:
    """The installs Claude considers in this repository, the one it loads first.

    A local or project install applies throughout the repository where it was made.
    Claude loads the first one it lists, even over a later install made in the current
    directory, and ignores one whose directory is gone.
    """
    records = []
    for row in rows:
        if row.get("id") != identity:
            continue
        scope = row.get("scope")
        if scope not in ("managed", "local", "project", "user"):
            raise StartupError(
                f"Unknown Claude installation scope {scope} for {identity}."
            )
        if scope in ("project", "local"):
            project = row.get("projectPath")
            if not isinstance(project, str) or not repository.holds(project):
                continue
        records.append(row)
    return sorted(records, key=lambda record: record["scope"] != "managed")


class ReceiptError(StartupError):
    """Claude lists an install whose Git commit it did not record."""


def _claude_installation(
    rows: list[dict[str, object]],
    directory: Path,
    identity: str,
    repository: _Repository,
    profile: Path,
    *,
    selected: bool = True,
) -> Installation | None:
    records = _repository_records(rows, identity, repository)
    if not records:
        return None
    row = records[0]
    if row.get("enabled") is not True:
        if not selected:
            return None
        raise StartupError(f"Enable {identity} in Claude for {directory}.")
    registry = as_object(
        read_object(profile / "plugins" / "installed_plugins.json").get("plugins")
    )
    for entry in as_rows(registry.get(identity, [])):
        if all(
            entry.get(key) == row.get(key)
            for key in ("scope", "installPath", "projectPath")
        ):
            revision, path = entry.get("gitCommitSha"), entry.get("installPath")
            if isinstance(revision, str) and isinstance(path, str):
                return Installation(Path(path), revision)
    if not selected:
        return None
    raise ReceiptError(f"Claude has no matching Git install receipt for {identity}.")


def _control(
    directory: Path, environment: Mapping[str, str], method: str
) -> dict[str, object]:
    """Read effective policy without authentication, hooks or a model prompt."""
    request = {
        "type": "control_request",
        "request_id": "tj",
        "request": {"subtype": method},
    }
    try:
        result = subprocess.run(
            [
                *HOST.command(),
                "--bare",
                "-p",
                "--no-session-persistence",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--verbose",
            ],
            input=json.dumps(request) + "\n",
            cwd=directory,
            env=environment,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            check=False,
            timeout=20,
        )
        for line in result.stdout.splitlines():
            message = as_object(json.loads(line))
            if message.get("type") == "control_response":
                response = as_object(message.get("response"))
                if (
                    response.get("request_id") == "tj"
                    and response.get("subtype") == "success"
                ):
                    return as_object(response.get("response"))
    except (subprocess.TimeoutExpired, OSError, ValueError) as error:
        raise StartupError(f"Cannot read Claude's native {method} response.") from error
    raise StartupError(f"Claude did not report {method} in {directory}.")


def _claude_hooks(
    directory: Path, plugins: Sequence[str], environment: Mapping[str, str]
) -> list[dict[str, object]]:
    for variable in ("CLAUDE_CODE_SIMPLE", "CLAUDE_CODE_SAFE_MODE"):
        if environment.get(variable, "").lower() in ("true", "on", "yes", "1"):
            raise StartupError(f"{variable} disables Claude plugin hooks.")
    listing = _control(directory, environment, "get_hooks_listing")
    policy = as_object(listing.get("policy"))
    for key in ("allDisabled", "managedOnly", "disabledByPolicy"):
        if not isinstance(policy.get(key), bool):
            raise StartupError("Claude returned an unknown hook policy.")
    if plugins and policy["disabledByPolicy"]:
        raise StartupError("Claude's managed policy disables all configured hooks.")
    forced: dict[str, object] | None = None
    if policy["allDisabled"] or policy["managedOnly"]:
        sources = as_rows(
            _control(directory, environment, "get_settings").get("sources")
        )
        forced = {}
        for source in sources:
            if source.get("source") == "policySettings":
                settings = as_object(source.get("settings"))
                forced.update(as_object(settings.get("enabledPlugins", {})))
        if any(forced.get(identity) is not True for identity in plugins):
            raise StartupError(
                "Claude's effective settings restrict the selected plugin hooks."
            )
    return [
        hook
        for hook in as_rows(listing.get("hooks"))
        if hook.get("source") == "pluginHook"
        and hook.get("event") == "SessionStart"
        and (forced is None or forced.get(str(hook.get("pluginName"))) is True)
    ]


def _lease(root: Path, path: Path) -> bool:
    # Claude records active package users alongside the installed files.
    relative = path.relative_to(root)
    if relative.parts == (".in_use",):
        return stat.S_ISDIR(path.lstat().st_mode)
    if (
        relative.parent != Path(".in_use")
        or not relative.name.isascii()
        or not relative.name.isdecimal()
    ):
        return False
    try:
        if not stat.S_ISREG(path.lstat().st_mode):
            return False
        lease = json.loads(path.read_bytes())
    except FileNotFoundError:
        return True  # The native process may already have released this lease.
    except ValueError:
        return False
    if not isinstance(lease, dict):
        return False
    return (
        str(lease.get("pid")) == relative.name
        and set(lease) <= {"pid", "procStart"}
        and ("procStart" not in lease or str(lease["procStart"]).isdecimal())
    )


def installation(
    directory: Path, identity: str, environment: Mapping[str, str]
) -> Installation | None:
    return _claude_installation(
        _claude_rows(directory, environment),
        directory,
        identity,
        _Repository.of(directory, environment),
        HOST.profile(environment),
    )


def startup_handlers(
    install: Installation,
) -> Iterator[tuple[Path, str, dict[str, object]]]:
    manifest = install.root / ".claude-plugin/plugin.json"
    declarations = read_object(manifest).get("hooks") if manifest.is_file() else None
    if not manifest.is_file() and not (install.root / "hooks/hooks.json").is_file():
        raise StartupError(f"Missing Claude plugin manifest at {install.root}.")
    return install.hook_handlers(manifest, declarations, merge_default=True)


def _startup_commands(install: Installation) -> list[tuple[str, str]]:
    commands = []
    for path, matcher, handler in startup_handlers(install):
        args = handler.get("args", [])
        if not isinstance(args, list) or not all(isinstance(arg, str) for arg in args):
            raise StartupError(
                f"Invalid Claude SessionStart command arguments in {path}."
            )
        # The native hook inventory renders exec-form command and arguments as text.
        commands.append((matcher, " ".join((str(handler["command"]), *args))))
    return commands


def check_startup(
    catalog: Catalog,
    directory: Path,
    plugins: Sequence[str],
    environment: Mapping[str, str],
) -> dict[str, Installation]:
    """Check each plugin's install against its pin, and return the installs."""
    rows = _claude_rows(directory, environment)
    repository = _Repository.of(directory, environment)
    profile = HOST.profile(environment)
    installations = {}
    for identity in plugins:
        install = _claude_installation(rows, directory, identity, repository, profile)
        selected_install = require_revision(
            identity, install, catalog.revisions[identity]
        )
        tree = published_tree(
            HOST,
            catalog,
            identity,
            selected_install.revision,
            environment,
            acquire=False,
        )
        tree.verify(selected_install.root, native_metadata=_lease)
        installations[identity] = (
            selected_install,
            _startup_commands(selected_install),
        )
    required = [
        identity for identity, (_, commands) in installations.items() if commands
    ]
    hooks = _claude_hooks(directory, required, environment)
    for identity, (selected_install, expected) in installations.items():
        selected = [hook for hook in hooks if hook.get("pluginName") == identity]
        require_commands(
            identity,
            expected,
            (
                (native_matcher(hook.get("matcher")), str(hook.get("commandText")))
                for hook in selected
                if hook.get("type") == "command"
            ),
        )
        commands = {str(hook.get("commandText")) for hook in selected}
        aliases = {
            other
            for hook in hooks
            if isinstance(other := hook.get("pluginName"), str)
            and hook.get("commandText") in commands
            and other != identity
        }
        for other in aliases:
            alias = _claude_installation(
                rows, directory, other, repository, profile, selected=False
            )
            selected_install.check_alias(
                identity,
                other,
                alias,
                tree=catalog.trees.get(identity) or catalog.trees.get(other),
                native_metadata=_lease,
            )
    return {identity: install for identity, (install, _) in installations.items()}
