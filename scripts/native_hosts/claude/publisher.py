"""Read Claude's registered startup handlers from the installed wheel."""

from pathlib import Path

from native_hosts.registry import Commands
from tjentic.hosts.claude import plugins
from tjentic.hosts.host import Host
from tjentic.plugins.worktree import session_selection
from tjentic.standards import conventions


def selection(project: Path, env: dict[str, str]) -> list[str]:
    return session_selection(project, plugins.settings, env).plugins


def prompt_rules(project: Path, env: dict[str, str]) -> dict[str, str]:
    """Each selected convention, as `tj` composes it into the system prompt."""
    rules = {
        f"claude/{convention.plugin}:{convention.name}": str(convention)
        for convention in conventions(Host.CLAUDE, project, env).items
    }
    # `tj` composes these too, so a set it left short would still match the request.
    known = "claude/python:domain-design"
    if "python@tjentic" in selection(project, env) and known not in rules:
        raise AssertionError(f"{project} lacks {known}")
    return rules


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
