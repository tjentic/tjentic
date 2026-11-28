"""Read Claude's registered startup handlers from the installed wheel."""

from pathlib import Path

from native_hosts.registry import Commands
from tjentic.hosts.claude import plugins
from tjentic.plugins.worktree import checked_selection


def selection(project: Path, env: dict[str, str]) -> list[str]:
    return checked_selection(project, plugins.HOST, plugins.selected, env)[1]


def commands(project: Path, enabled: set[str], env: dict[str, str]) -> Commands:
    for identity in sorted(enabled):
        install = plugins.installation(project, identity, env)
        assert install is not None
        # Native listings display Claude's exec-form argv as one string.
        # Read the installed manifest to preserve its argument boundaries.
        for _, matcher, handler in plugins.startup_handlers(install):
            executable = handler["command"]
            assert isinstance(executable, str)
            command: str | list[str] = executable
            args = handler.get("args")
            if args is not None:
                assert isinstance(args, list) and all(
                    isinstance(arg, str) for arg in args
                )
                command = [
                    part.replace("${CLAUDE_PLUGIN_ROOT}", str(install.root))
                    for part in (executable, *args)
                ]
            yield identity, install.root, matcher, command
