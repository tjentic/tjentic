import json
import stat
import subprocess
from collections.abc import Iterator, Mapping, Sequence
from contextlib import contextmanager, suppress
from pathlib import Path

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.plugins.catalog import Catalog, Marketplace, ReadFile, read_file
from tjentic.plugins.publisher import published_tree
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
from tjentic.plugins.worktree import Worktrees

HOST = Host.CLAUDE
_REMOVABLE_SCOPES = ("user", "project", "local")


def selected(root: Path, directory: Path, read: ReadFile = read_file) -> Catalog | None:
    settings = root / ".claude" / "settings.json"
    contents = read(settings)
    try:
        data = json.loads(contents.decode("utf-8-sig")) if contents else {}
        plugins = data.get("enabledPlugins", {})
        if not isinstance(plugins, dict):
            raise ValueError("expected an enabledPlugins table")
        active = {key for key, enabled in plugins.items() if enabled is True}
        declarations = data.get("extraKnownMarketplaces", {})
        markets = {}
        for name in {key.partition("@")[2] for key in active}.intersection(
            declarations
        ):
            source = declarations[name]["source"]
            kind = source["source"]
            if kind == "github":
                url = f"https://github.com/{source['repo']}.git"
            elif kind == "git":
                url = source["url"]
            elif kind == "directory":
                url = source["path"]
            else:
                raise ValueError(f"unsupported marketplace source {kind} for {name}")
            markets[name] = Marketplace(
                url, source.get("ref"), local=kind == "directory"
            )
    except (AttributeError, KeyError, TypeError, ValueError) as error:
        raise TjenticError(f"Invalid {settings}: {error}") from error
    return Catalog.project(root, active, markets)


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
    if refresh:
        for name, publisher in catalog.marketplaces.items():
            if publisher is None:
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
    registry = HOST.profile(environment) / "plugins" / "known_marketplaces.json"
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
    worktrees = Worktrees.of(directory, environment)

    def records(identity: str) -> list[dict[str, object]]:
        return _repository_records(
            _claude_rows(directory, environment), identity, worktrees
        )

    def enabled(identity: str) -> bool:
        found = records(identity)
        return bool(found) and found[0].get("enabled") is True

    def ready(identity: str) -> bool:
        if not enabled(identity):
            return False
        pin = catalog.revisions[identity]
        installed = installation(directory, identity, environment)
        if installed is None or (pin and installed.revision != pin):
            return False
        tree = published_tree(
            HOST, catalog, identity, installed.revision, environment, acquire=True
        )
        try:
            tree.verify(installed.root, native_metadata=_lease, acquire=True)
        except TreeError:
            return False
        return True

    stale = [
        identity
        for identity in plugins
        if not catalog.revisions[identity] or not ready(identity)
    ]
    if not stale:
        return

    def invoke(*args: str) -> None:
        _plugin_command(catalog.root, environment, *args)

    for identity in stale:
        pin = catalog.revisions[identity]
        if not enabled(identity):
            invoke("install", identity, "--scope", "local")
        if (pin is None or not ready(identity)) and (found := records(identity)):
            # Claude updates the copy it loads, whichever worktree installed it.
            invoke("update", identity, "--scope", str(found[0]["scope"]))
        if not ready(identity):
            # A native registration can retain a correct SHA for a damaged cache.
            # Replace this repository's local copies, retaining the plugin's user data.
            for record in records(identity):
                if record["scope"] == "local":
                    _plugin_command(
                        Path(str(record["projectPath"])),
                        environment,
                        "uninstall",
                        identity,
                        "--scope",
                        "local",
                        "--keep-data",
                    )
            invoke("install", identity, "--scope", "local")
        if not ready(identity):
            raise TjenticError(
                f"Claude did not install the selected revision of {identity}."
            )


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
    rows: list[dict[str, object]], identity: str, worktrees: Worktrees
) -> list[dict[str, object]]:
    """The installs Claude considers in this repository, the one it loads first.

    A local or project install applies to every worktree of the repository where it was
    made. Claude loads the first one it lists, even over a later install made in the
    current directory, and ignores one whose directory is gone.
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
            if not isinstance(project, str) or not worktrees.holds(Path(project)):
                continue
        records.append(row)
    return sorted(records, key=lambda record: record["scope"] != "managed")


def _claude_installation(
    rows: list[dict[str, object]],
    directory: Path,
    identity: str,
    worktrees: Worktrees,
    profile: Path,
    *,
    selected: bool = True,
) -> Installation | None:
    records = _repository_records(rows, identity, worktrees)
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
    for entry in as_rows(registry.get(identity)):
        if all(
            entry.get(key) == row.get(key)
            for key in ("scope", "installPath", "projectPath")
        ):
            revision, path = entry.get("gitCommitSha"), entry.get("installPath")
            if isinstance(revision, str) and isinstance(path, str):
                return Installation(Path(path), revision)
    if not selected:
        return None
    raise StartupError(f"Claude has no matching Git install receipt for {identity}.")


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
        Worktrees.of(directory, environment),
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
) -> None:
    rows = _claude_rows(directory, environment)
    worktrees = Worktrees.of(directory, environment)
    profile = HOST.profile(environment)
    installations = {}
    for identity in plugins:
        install = _claude_installation(rows, directory, identity, worktrees, profile)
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
                rows, directory, other, worktrees, profile, selected=False
            )
            selected_install.check_alias(
                identity,
                other,
                alias,
                tree=catalog.trees.get(identity) or catalog.trees.get(other),
                native_metadata=_lease,
            )
