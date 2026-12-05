"""Read Codex's registered startup handlers from the installed wheel."""

from pathlib import Path

from native_hosts.registry import Commands
from tjentic.hosts.codex import plugins
from tjentic.hosts.codex.server import codex_server
from tjentic.plugins.startup import as_rows, native_matcher
from tjentic.plugins.worktree import session_selection


def prompt_rules(project: Path, env: dict[str, str]) -> dict[str, str]:
    """None yet: `tj codex` puts no conventions in the prompt until stage 5b."""
    return {}


def selection(project: Path, env: dict[str, str]) -> list[str]:
    return session_selection(project, plugins.settings, env).plugins


MANIFEST_DIRECTORIES = (".codex-plugin", ".claude-plugin", ".cursor-plugin")


def plugin_root(source: Path) -> Path:
    for parent in source.parents:
        # A manifest directory, which can hold the registered hooks.json, sits inside
        # the root it describes.
        if parent.name in MANIFEST_DIRECTORIES:
            continue
        if (parent / "plugin.json").is_file() or any(
            (parent / name / "plugin.json").is_file() for name in MANIFEST_DIRECTORIES
        ):
            return parent
    raise ValueError(f"No publisher manifest above the registered hook {source}")


def commands(project: Path, enabled: set[str], env: dict[str, str]) -> Commands:
    options = plugins.launch_options(project, env)
    with codex_server(project, env, options) as server:
        groups = as_rows(server.request("hooks/list", {"cwds": [str(project)]})["data"])
    for group in groups:
        for hook in as_rows(group["hooks"]):
            plugin = hook.get("pluginId")
            if (
                isinstance(plugin, str)
                and plugin in enabled
                and hook["eventName"] == "sessionStart"
            ):
                assert hook["trustStatus"] in ("trusted", "managed") and hook["enabled"]
                source, command = hook["sourcePath"], hook["command"]
                assert isinstance(source, str) and isinstance(command, str)
                root = plugin_root(Path(source))
                yield (
                    plugin,
                    root,
                    native_matcher(hook.get("matcher")),
                    command,
                )
